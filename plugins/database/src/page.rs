//! The pages for database files and servers. Each tab has a thread that owns its connection,
//! handles its events in order and renders it.

use crate::db::{Cell, Column, Database, MAX_CELL, MAX_COUNT, Object, Output, Query, Stop, clip};
use crate::server::{self, Found, Server};
use crate::sqlite::{Db, OpenError};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;
use winc_plugin::{Call, Fault, Handler, Host, Lease, Reply, has, number};

/// The page of a database file.
const FILE: &str = "database";
/// The page of a database server.
const SERVER: &str = "server";
/// Node types the page uses.
const NODES: [&str; 9] = [
    "box", "tabs", "select", "input", "button", "table", "code", "heading", "text",
];
/// Servers listed from files.
const MAX_FOUND: usize = 20;
/// Options of a dropdown.
const MAX_OPTIONS: usize = 1000;
/// Characters kept of a name in a dropdown, a header or a note.
const MAX_NAME: usize = 120;
/// Cells of a table node, header row included.
const MAX_CELLS: usize = 10_000;
/// Columns of a table node.
const MAX_COLUMNS: usize = 256;
/// Rows of a data page.
const MAX_ROWS: usize = 100;
/// Characters of the data table, of the structure tables and of a query result. Winc keeps at most
/// 1,000,000 characters per page, dropdowns and SQL included.
const DATA_TEXT: usize = 300_000;
const STRUCTURE_TEXT: usize = 150_000;
const RESULT_TEXT: usize = 150_000;
/// Characters a plain code node shows. Longer SQL goes into a disabled code field.
const MAX_CODE: usize = 2000;
/// Characters a disabled code field holds.
const MAX_CODE_FIELD: usize = 100_000;
/// Characters of the query field.
const MAX_SQL: usize = 50_000;
/// How long a page is busy before it says so.
const BUSY_AFTER: Duration = Duration::from_millis(300);
/// How long the text of the active document may take to arrive.
const EDITOR_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a remote file may take to arrive.
const READ_TIMEOUT: Duration = Duration::from_secs(300);

pub fn fault_key(_: Fault) -> &'static str {
    "failed"
}

/// A tab as its thread and the message loop share it.
struct Link {
    host: Host,
    page: &'static str,
    tab: u64,
    /// Stops the query that is running.
    stop: Mutex<Option<Stop>>,
    /// The number of the event being handled, or `None` while the tab is idle.
    job: Mutex<Option<u64>>,
}

/// The value of `mutex`, also after a panic while it was locked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    fn send(&self, method: &str, mut params: Value) {
        params["page"] = self.page.into();
        params["tab"] = self.tab.into();
        self.host.notify(method, params);
    }

    fn render(&self, nodes: Value) {
        self.send("winc/render", json!({"width":"wide","nodes":nodes}));
    }

    /// Replaces the children of the box `id`.
    fn update(&self, id: &str, children: Value) {
        self.send(
            "winc/update",
            json!({"width":"wide","id":id,"node":group(id, children)}),
        );
    }

    /// Stops the running query without waiting for the server.
    fn stop(&self) {
        if let Some(stop) = lock(&self.stop).clone() {
            thread::spawn(move || stop());
        }
    }

    /// Marks the tab busy with event `number` until the result is dropped.
    fn busy(self: &Arc<Self>, number: u64) -> Busy {
        *lock(&self.job) = Some(number);
        let link = self.clone();
        thread::spawn(move || {
            thread::sleep(BUSY_AFTER);
            let job = lock(&link.job);
            if *job == Some(number) {
                let mut row = vec![json!({"type":"text","muted":true,"text":link.host.tr("busy")})];
                if lock(&link.stop).is_some() {
                    row.push(json!({"type":"button","id":"cancel","text":link.host.tr("cancel")}));
                }
                link.update(
                    "status",
                    json!([{"type":"box","direction":"row","gap":8,"children":row}]),
                );
            }
        });
        Busy(self.clone())
    }
}

struct Busy(Arc<Link>);

impl Drop for Busy {
    fn drop(&mut self) {
        let mut job = lock(&self.0.job);
        *job = None;
        self.0.update("status", json!([]));
    }
}

/// What a tab shows.
enum Screen {
    Connect(Form),
    Browse(Session),
}

/// The fields for the address of a server.
#[derive(Default)]
struct Form {
    found: Vec<Found>,
    url: String,
    password: String,
    error: Option<String>,
}

/// An open database and what the page shows of it.
struct Session {
    db: Box<dyn Database>,
    /// Whether the page can disconnect.
    server: bool,
    objects: Vec<Object>,
    total: usize,
    object: usize,
    /// 0 for no order, otherwise the shown column `sort - 1`.
    sort: usize,
    descending: bool,
    /// The filter applied to the rows.
    filter: String,
    /// The text in the filter field, applied on Enter.
    draft: String,
    offset: u64,
    /// The rows of a data page of the object.
    page_rows: u64,
    /// The selected tab of the page: 0 for data, 1 for structure, 2 for a query.
    view: u64,
    /// The text of the query field.
    sql: String,
    /// Counts the texts put into the query field, which keeps its own text under one id.
    sql_number: u64,
    /// The nodes of the last query result.
    result: Vec<Value>,
}

struct Tab {
    events: Sender<(String, Value)>,
    link: Arc<Link>,
}

#[derive(Default)]
struct State {
    supported: bool,
    /// The folder of the window when it is on this computer.
    folder: Option<PathBuf>,
    tabs: HashMap<u64, Tab>,
}

#[derive(Default)]
pub struct Plugin {
    state: Mutex<State>,
}

/// A column box whose children [`Link::update`] can replace.
fn group(id: &str, children: Value) -> Value {
    json!({"type":"box","id":id,"gap":8,"children":children})
}

fn error(text: &str) -> Value {
    json!({"type":"text","tone":"error","text":text})
}

/// The message `key` with `{reason}` replaced by `e`.
fn reason(host: &Host, key: &str, e: impl ToString) -> String {
    host.messages().format(key, &[("reason", &e.to_string())])
}

/// Opens the file of a `winc/pageOpened` notification. A remote file is read through Winc.
fn open(host: &Host, tab: u64, p: &Value) -> Result<Db, String> {
    let failed = |e: OpenError| match e {
        OpenError::NotSqlite => host.tr("notsqlite").to_owned(),
        OpenError::Io(e) => reason(host, "unreadable", e),
        OpenError::Sqlite(e) => reason(host, "error", e),
    };
    if let Some(path) = p["path"].as_str() {
        return Db::open(Path::new(path)).map_err(failed);
    }
    let remote = p["remote"].clone();
    if !remote.is_object() {
        return Err(host.tr("nofile").to_owned());
    }
    let reply = host.request(
        "winc/readFile",
        json!({"tab":tab,"remote":remote,"staged":true}),
        READ_TIMEOUT,
        &Default::default(),
    );
    let bytes = reply
        .and_then(|r| {
            let lease = Lease::parse(&r["content"])?;
            lease.read(number(&r["content"]["bytes"])?, &Default::default())
        })
        .map_err(|e| {
            let message = e.to_value(host.messages())["message"].take();
            reason(host, "unreadable", message.as_str().unwrap_or_default())
        })?;
    Db::from_bytes(bytes).map_err(failed)
}

fn session(host: &Host, mut db: Box<dyn Database>, server: bool) -> Result<Session, String> {
    let (objects, total) = db
        .objects(MAX_OPTIONS)
        .map_err(|e| reason(host, "error", e))?;
    Ok(Session {
        db,
        server,
        objects,
        total,
        object: 0,
        sort: 0,
        descending: false,
        filter: String::new(),
        draft: String::new(),
        offset: 0,
        page_rows: 0,
        view: 0,
        sql: String::new(),
        sql_number: 0,
        result: Vec::new(),
    })
}

/// The largest length up to [`MAX_CELL`] that cells of `lengths` characters can be cut to
/// and still fit in `budget` characters together.
fn cell_cap(lengths: &[usize], budget: usize) -> usize {
    let fits = |cap: usize| lengths.iter().map(|n| (*n).min(cap)).sum::<usize>() <= budget;
    let (mut low, mut high) = (1, MAX_CELL);
    while low < high {
        let mid = (low + high).div_ceil(2);
        if fits(mid) { low = mid } else { high = mid - 1 }
    }
    low
}

/// A table node from `head` and `body`, its cells cut to fit `budget` characters.
fn table(head: Vec<String>, body: Vec<Vec<String>>, budget: usize) -> Value {
    let lengths: Vec<usize> = (head.iter())
        .chain(body.iter().flatten())
        .map(|t| t.chars().count())
        .collect();
    let cap = cell_cap(&lengths, budget);
    let cut = |row: Vec<String>| -> Vec<String> { row.iter().map(|t| clip(t, cap)).collect() };
    let body: Vec<Vec<String>> = body.into_iter().map(cut).collect();
    json!({"type":"table","head":[cut(head)],"body":body})
}

fn muted(text: String) -> Value {
    json!({"type":"text","muted":true,"text":text})
}

fn more(host: &Host, shown: usize, total: usize) -> Value {
    let (shown, total) = (shown.to_string(), total.to_string());
    muted(
        host.messages()
            .format("more", &[("shown", &shown), ("total", &total)]),
    )
}

impl Session {
    /// The nodes of the whole page.
    fn nodes(&mut self, host: &Host) -> Value {
        let mut head = Vec::new();
        if !self.objects.is_empty() {
            let qualified = (self.objects.iter()).any(|o| o.schema != self.objects[0].schema);
            let options: Vec<String> = (self.objects.iter())
                .map(|o| {
                    let name = if qualified {
                        clip(&format!("{}.{}", o.schema, o.name), MAX_NAME)
                    } else {
                        clip(&o.name, MAX_NAME)
                    };
                    if o.view {
                        host.messages().format("object.view", &[("name", &name)])
                    } else {
                        name
                    }
                })
                .collect();
            head.push(
                json!({"type":"select","id":"object","label":host.tr("label.object"),
                "options":options,"value":self.object}),
            );
        }
        if self.server {
            head.push(json!({"type":"button","id":"disconnect","text":host.tr("disconnect")}));
        }
        let mut nodes = vec![json!({"type":"box","direction":"row","gap":8,"children":head})];
        if self.total > self.objects.len() {
            nodes.push(more(host, self.objects.len(), self.total));
        }
        nodes.push(group("status", json!([])));
        if self.objects.is_empty() {
            nodes.push(muted(host.tr("empty").to_owned()));
            nodes.push(self.query(host));
            return Value::Array(nodes);
        }
        let (data, structure) = match self.db.columns(&self.objects[self.object]) {
            Ok(columns) => (self.data(host, &columns), self.structure(host, &columns)),
            Err(e) => {
                let node = error(&reason(host, "error", e));
                (json!([node]), json!([node]))
            }
        };
        nodes.push(json!({"type":"tabs","id":"view","selected":self.view,
            "titles":[host.tr("tab.data"),host.tr("tab.structure"),host.tr("tab.query")],
            "children":[{"type":"box","gap":8,"children":data},
                {"type":"box","gap":8,"children":structure},
                self.query(host)]}));
        Value::Array(nodes)
    }

    fn query(&self, host: &Host) -> Value {
        json!({"type":"box","gap":8,"children":[
            group("editor", json!([self.editor(host)])),
            {"type":"box","direction":"row","gap":8,"children":[
                {"type":"button","id":"run","text":host.tr("run"),"primary":true},
                {"type":"button","id":"load","text":host.tr("load"),"tooltip":host.tr("load.tip")},
            ]},
            group("result", json!(self.result)),
        ]})
    }

    fn editor(&self, host: &Host) -> Value {
        json!({"type":"code","id":format!("sql-{}", self.sql_number),"language":"sql",
            "editable":true,"label":host.tr("label.query"),"text":self.sql})
    }

    /// Runs the text of the query field and keeps the nodes of its result.
    fn run(&mut self, host: &Host) {
        let output = match self.db.run(&self.sql, MAX_ROWS + 1) {
            Ok(Some(output)) => output,
            Ok(None) => return self.result = vec![error(host.tr("query.readonly"))],
            Err(e) => return self.result = vec![error(&reason(host, "error", e))],
        };
        let Output { columns, mut rows } = output;
        let shown = columns.len().min(MAX_COLUMNS);
        let limit = rows_for(shown);
        let note = if rows.is_empty() {
            host.tr("rows.empty").to_owned()
        } else if rows.len() > limit {
            (host.messages()).format("rows.first", &[("count", &limit.to_string())])
        } else {
            (host.messages()).format("rows.count", &[("count", &rows.len().to_string())])
        };
        rows.truncate(limit);
        let head = columns[..shown].iter().map(|c| clip(c, MAX_NAME)).collect();
        let body = (rows.into_iter())
            .map(|row| row.into_iter().take(shown).map(|c| text(host, c)).collect())
            .collect();
        self.result = vec![muted(note), table(head, body, RESULT_TEXT)];
        if columns.len() > shown {
            self.result.push(more(host, shown, columns.len()));
        }
    }

    fn data(&mut self, host: &Host, columns: &[Column]) -> Value {
        let shown: Vec<&Column> = columns.iter().take(MAX_COLUMNS).collect();
        let searched: Vec<&Column> = columns.iter().filter(|c| c.textual()).collect();
        let query = Query {
            object: &self.objects[self.object],
            columns: &shown,
            searched: &searched,
            filter: &self.filter,
            sort: (self.sort.checked_sub(1))
                .and_then(|i| shown.get(i))
                .map(|c| (c.name.as_str(), self.descending)),
        };
        let mut sorts = vec![host.tr("sort.none").to_owned()];
        sorts.extend(shown.iter().map(|c| clip(&c.name, MAX_NAME)));
        let placeholder = if searched.is_empty() {
            "filter.none"
        } else {
            "filter.placeholder"
        };
        let mut nodes = vec![json!({"type":"box","direction":"row","gap":8,"children":[
            {"type":"select","id":"sort","label":host.tr("label.sort"),"options":sorts,
                "value":self.sort},
            {"type":"select","id":"order","kind":"buttons","disabled":self.sort == 0,
                "options":[host.tr("order.asc"),host.tr("order.desc")],
                "value":u8::from(self.descending)},
            {"type":"input","id":"filter","label":host.tr("label.filter"),
                "placeholder":host.tr(placeholder),"value":self.draft,
                "disabled":searched.is_empty()},
        ]})];
        if columns.len() > shown.len() {
            nodes.push(more(host, shown.len(), columns.len()));
        }
        let limit = rows_for(shown.len());
        self.page_rows = limit as u64;
        let fetched = (self.db.rows(&query, self.offset, limit as u64 + 1))
            .and_then(|rows| Ok((rows, self.db.count(&query)?)));
        let (mut rows, count) = match fetched {
            Ok(fetched) => fetched,
            Err(e) => {
                nodes.push(error(&reason(host, "error", e)));
                return Value::Array(nodes);
            }
        };
        let next = rows.len() > limit;
        rows.truncate(limit);
        let range = if rows.is_empty() {
            host.tr("rows.empty").to_owned()
        } else {
            let total = if count > MAX_COUNT {
                format!("{MAX_COUNT}+")
            } else {
                count.to_string()
            };
            let (first, last) = (self.offset + 1, self.offset + rows.len() as u64);
            host.messages().format(
                "rows",
                &[
                    ("first", &first.to_string()),
                    ("last", &last.to_string()),
                    ("total", &total),
                ],
            )
        };
        if !rows.is_empty() {
            let head = shown.iter().map(|c| clip(&c.name, MAX_NAME)).collect();
            let body = (rows.into_iter())
                .map(|row| row.into_iter().map(|c| text(host, c)).collect())
                .collect();
            nodes.push(table(head, body, DATA_TEXT));
        }
        nodes.push(json!({"type":"box","direction":"row","gap":8,"children":[
            {"type":"button","id":"prev","text":host.tr("prev"),"disabled":self.offset == 0},
            {"type":"text","text":range},
            {"type":"button","id":"next","text":host.tr("next"),"disabled":!next},
        ]}));
        Value::Array(nodes)
    }

    fn structure(&mut self, host: &Host, columns: &[Column]) -> Value {
        let object = &self.objects[self.object];
        let failure = |e: String| error(&reason(host, "error", e));
        let yes = || host.tr("yes").to_owned();
        let mut nodes = vec![json!({"type":"heading","text":host.tr("heading.columns")})];
        let rows = MAX_CELLS / 5 - 1;
        let keys = [
            "column.name",
            "column.type",
            "column.notnull",
            "column.default",
            "column.key",
        ];
        let head = keys.map(|k| host.tr(k).to_owned()).to_vec();
        let body = (columns.iter().take(rows))
            .map(|c| {
                vec![
                    clip(&c.name, MAX_NAME),
                    c.kind.clone(),
                    if c.not_null { yes() } else { String::new() },
                    c.default.clone().unwrap_or_default(),
                    if c.key > 0 {
                        c.key.to_string()
                    } else {
                        String::new()
                    },
                ]
            })
            .collect();
        nodes.push(table(head, body, STRUCTURE_TEXT));
        if columns.len() > rows {
            nodes.push(more(host, rows, columns.len()));
        }
        nodes.push(json!({"type":"heading","text":host.tr("heading.indexes")}));
        match self.db.indexes(object, MAX_CELLS / 3 - 1) {
            Ok((indexes, _)) if indexes.is_empty() => {
                nodes.push(muted(host.tr("indexes.none").to_owned()));
            }
            Ok((indexes, total)) => {
                let head = ["index.name", "index.unique", "index.columns"]
                    .map(|k| host.tr(k).to_owned())
                    .to_vec();
                let shown = indexes.len();
                let body = (indexes.into_iter())
                    .map(|i| {
                        let unique = if i.unique { yes() } else { String::new() };
                        vec![i.name, unique, i.columns.join(", ")]
                    })
                    .collect();
                nodes.push(table(head, body, STRUCTURE_TEXT / 3));
                if total > shown {
                    nodes.push(more(host, shown, total));
                }
            }
            Err(e) => nodes.push(failure(e)),
        }
        match self.db.sql(object) {
            Ok(statements) if statements.is_empty() => {}
            Ok(statements) => {
                nodes.push(json!({"type":"heading","text":host.tr("heading.sql")}));
                let sql = statements.join(";\n\n") + ";";
                let node = if sql.chars().count() <= MAX_CODE {
                    json!({"type":"code","language":"sql","text":sql})
                } else {
                    json!({"type":"code","id":"sql","language":"sql","editable":true,
                        "disabled":true,"text":clip(&sql, MAX_CODE_FIELD)})
                };
                nodes.push(node);
            }
            Err(e) => nodes.push(failure(e)),
        }
        Value::Array(nodes)
    }

    /// Applies an event to the page. Whether the page changed.
    fn event(&mut self, method: &str, p: &Value) -> bool {
        let id = p["id"].as_str().unwrap_or_default();
        let index = p["value"].as_u64();
        match (method, id) {
            ("winc/change", "object") => match index {
                Some(n) if (n as usize) < self.objects.len() => {
                    self.object = n as usize;
                    self.sort = 0;
                    self.descending = false;
                    self.filter.clear();
                    self.draft.clear();
                    self.offset = 0;
                }
                _ => return false,
            },
            ("winc/change", "sort") => match index {
                Some(n) if n as usize <= MAX_COLUMNS => {
                    self.sort = n as usize;
                    self.offset = 0;
                }
                _ => return false,
            },
            ("winc/change", "order") => {
                self.descending = index == Some(1);
                self.offset = 0;
            }
            ("winc/change", "view") => {
                self.view = index.unwrap_or_default();
                return false;
            }
            ("winc/input", "filter") => {
                self.draft = p["value"].as_str().unwrap_or_default().to_owned();
                return false;
            }
            ("winc/submit", "filter") => {
                self.draft = p["value"].as_str().unwrap_or_default().to_owned();
                self.filter = self.draft.clone();
                self.offset = 0;
            }
            ("winc/click", "prev") => self.offset = self.offset.saturating_sub(self.page_rows),
            ("winc/click", "next") => self.offset += self.page_rows,
            _ => return false,
        }
        true
    }

    /// Handles an event of the query view. Whether it was one.
    fn query_event(&mut self, link: &Link, method: &str, p: &Value) -> bool {
        let host = &link.host;
        let id = p["id"].as_str().unwrap_or_default();
        let field = id.starts_with("sql-");
        if field && let Some(value) = p["value"].as_str() {
            self.sql = value.to_owned();
        }
        match (method, id) {
            ("winc/submit", _) if field => {}
            ("winc/input", _) if field => return true,
            ("winc/click", "run") => {}
            ("winc/click", "load") => {
                match selected_text(host) {
                    Ok(text) => {
                        self.sql = text;
                        self.sql_number += 1;
                        self.result.clear();
                        link.update("editor", json!([self.editor(host)]));
                    }
                    Err(text) => self.result = vec![error(&text)],
                }
                link.update("result", json!(self.result));
                return true;
            }
            _ => return false,
        }
        if !self.sql.trim().is_empty() {
            self.run(host);
            link.update("result", json!(self.result));
        }
        true
    }
}

/// The selection in the active text document, or its whole text without one.
fn selected_text(host: &Host) -> Result<String, String> {
    let reply = (host.request(
        "winc/getEditor",
        json!({}),
        EDITOR_TIMEOUT,
        &Default::default(),
    ))
    .map_err(|e| {
        let message = e.to_value(host.messages())["message"].take();
        reason(host, "load.failed", message.as_str().unwrap_or_default())
    })?;
    let text = (reply["text"].as_str()).ok_or_else(|| host.tr("load.none").to_owned())?;
    let selection = &reply["selections"][0];
    let at = |place: &Value| {
        let line = place["line"].as_u64()?.checked_sub(1)? as usize;
        let column = place["column"].as_u64()?.checked_sub(1)? as usize;
        let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
        let rest = &text[start..];
        Some(
            start
                + rest
                    .char_indices()
                    .nth(column)
                    .map_or(rest.len(), |(i, _)| i),
        )
    };
    let text = match (at(&selection["start"]), at(&selection["end"])) {
        (Some(start), Some(end)) if start < end => &text[start..end],
        _ => text,
    };
    if text.chars().count() > MAX_SQL {
        let max = MAX_SQL.to_string();
        return Err(host.messages().format("load.long", &[("max", &max)]));
    }
    Ok(text.to_owned())
}

impl Form {
    fn new(folder: Option<&Path>) -> Self {
        Self {
            found: folder.map(server::find).unwrap_or_default(),
            ..Default::default()
        }
    }

    fn nodes(&self, host: &Host) -> Value {
        let mut nodes = vec![group("status", json!([]))];
        if let Some(text) = &self.error {
            nodes.push(error(text));
        }
        if !self.found.is_empty() {
            nodes.push(json!({"type":"heading","text":host.tr("heading.found")}));
        }
        for (i, found) in self.found.iter().enumerate().take(MAX_FOUND) {
            let label = clip(&found.server.label(), MAX_NAME);
            let origin = clip(&format!("{} · {}", found.variable, found.file), MAX_NAME);
            nodes.push(json!({"type":"box","direction":"row","gap":8,"children":[
                {"type":"button","id":format!("found-{i}"),"text":label},
                muted(origin),
            ]}));
        }
        nodes.extend([
            json!({"type":"heading","text":host.tr("heading.address")}),
            json!({"type":"input","id":"url","label":host.tr("label.url"),"value":self.url,
                "placeholder":"postgres://user@localhost:5432/database"}),
            json!({"type":"input","id":"password","kind":"password","value":"",
                "label":host.tr("label.password")}),
            json!({"type":"button","id":"connect","text":host.tr("connect"),"primary":true}),
            muted(host.tr("connect.note").to_owned()),
        ]);
        Value::Array(nodes)
    }

    /// Applies an event to the form. The server to connect to, if the event asks for one.
    fn event(&mut self, host: &Host, method: &str, p: &Value) -> Option<Server> {
        let id = p["id"].as_str().unwrap_or_default();
        if let Some(value) = p["value"].as_str() {
            match id {
                "url" => self.url = value.to_owned(),
                "password" => self.password = value.to_owned(),
                _ => {}
            }
        }
        match (method, id) {
            ("winc/submit", _) | ("winc/click", "connect") => {
                let server = Server::parse(&self.url);
                if server.is_none() {
                    self.error = Some(host.tr("badurl").to_owned());
                }
                server.map(|s| s.with_password(&self.password))
            }
            ("winc/click", _) => {
                let index: usize = id.strip_prefix("found-")?.parse().ok()?;
                Some(self.found.get(index)?.server.clone())
            }
            _ => None,
        }
    }
}

/// The rows of a data page with `columns` columns, which fit the cell limit with the header.
fn rows_for(columns: usize) -> usize {
    (MAX_CELLS / columns.clamp(1, MAX_COLUMNS) - 1).min(MAX_ROWS)
}

fn text(host: &Host, cell: Cell) -> String {
    match cell {
        Cell::Null => "NULL".to_owned(),
        Cell::Text(text) => text,
        Cell::Blob(bytes) => host
            .messages()
            .format("blob", &[("bytes", &bytes.to_string())]),
    }
}

/// Shows a tab and handles its events until it closes.
fn run(
    link: &Arc<Link>,
    folder: Option<PathBuf>,
    params: &Value,
    events: &Receiver<(String, Value)>,
) {
    let host = &link.host;
    let browse = |mut session: Session| {
        *lock(&link.stop) = Some(session.db.stop());
        link.render(session.nodes(host));
        Screen::Browse(session)
    };
    let connect = |form: Form| {
        *lock(&link.stop) = None;
        link.render(form.nodes(host));
        Screen::Connect(form)
    };
    let mut screen = if link.page == SERVER {
        connect(Form::new(folder.as_deref()))
    } else {
        match open(host, link.tab, params).and_then(|db| session(host, Box::new(db), false)) {
            Ok(session) => browse(session),
            Err(text) => return link.render(json!([error(&text)])),
        }
    };
    for (number, (method, p)) in (1..).zip(events) {
        let _busy = (method != "winc/input").then(|| link.busy(number));
        screen = match screen {
            Screen::Connect(mut form) => {
                let Some(server) = form.event(host, &method, &p) else {
                    if method != "winc/input" {
                        link.render(form.nodes(host));
                    }
                    screen = Screen::Connect(form);
                    continue;
                };
                match (server.connect())
                    .map_err(|e| reason(host, "connect.failed", e))
                    .and_then(|db| session(host, db, true))
                {
                    Ok(session) => {
                        link.send("winc/setTitle", json!({"title":server.title()}));
                        browse(session)
                    }
                    Err(text) => {
                        form.error = Some(text);
                        connect(form)
                    }
                }
            }
            Screen::Browse(session) if method == "winc/click" && p["id"] == "disconnect" => {
                drop(session);
                link.send("winc/setTitle", json!({"title":""}));
                connect(Form::new(folder.as_deref()))
            }
            Screen::Browse(mut session) => {
                if !session.query_event(link, &method, &p) && session.event(&method, &p) {
                    link.render(session.nodes(host));
                }
                Screen::Browse(session)
            }
        };
    }
}

impl Plugin {
    fn opened(&self, host: &Host, page: &'static str, p: Value) {
        let Ok(tab) = number(&p["tab"]) else { return };
        let link = Arc::new(Link {
            host: host.clone(),
            page,
            tab,
            stop: Mutex::default(),
            job: Mutex::default(),
        });
        let mut state = lock(&self.state);
        if !state.supported {
            return link.render(json!([error(host.tr("upgrade"))]));
        }
        let (events, received) = channel();
        let folder = state.folder.clone();
        state.tabs.insert(
            tab,
            Tab {
                events,
                link: link.clone(),
            },
        );
        thread::spawn(move || run(&link, folder, &p, &received));
    }
}

/// The folder of a `workspace` object when it is on this computer.
fn local_folder(workspace: &Value) -> Option<PathBuf> {
    if !workspace["remote"].is_null() {
        return None;
    }
    workspace["path"].as_str().map(PathBuf::from)
}

impl Handler for Plugin {
    fn notify(&self, host: &Host, method: &str, p: Value) {
        match method {
            "winc/initialize" => {
                let init = host.init();
                let nodes = &init.capabilities()["nodes"];
                let mut state = lock(&self.state);
                state.supported = NODES.iter().all(|n| has(nodes, n));
                state.folder = local_folder(&init.params()["workspace"]);
            }
            "winc/workspaceChanged" => lock(&self.state).folder = local_folder(&p),
            "winc/pageOpened" => match p["page"].as_str() {
                Some(FILE) => self.opened(host, FILE, p),
                Some(SERVER) => self.opened(host, SERVER, p),
                _ => {}
            },
            "winc/pageClosed" => {
                if let Ok(tab) = number(&p["tab"])
                    && let Some(tab) = lock(&self.state).tabs.remove(&tab)
                {
                    tab.link.stop();
                }
            }
            "winc/change" | "winc/input" | "winc/submit" | "winc/click" => {
                let Ok(tab) = number(&p["tab"]) else { return };
                if let Some(tab) = lock(&self.state).tabs.get(&tab) {
                    if method == "winc/click" && p["id"] == "cancel" {
                        tab.link.stop();
                    } else {
                        let _ = tab.events.send((method.to_owned(), p));
                    }
                }
            }
            _ => {}
        }
    }

    fn request(&self, _: &Host, _: &mut Call) -> Reply {
        Err(Fault::Method.into())
    }
}
