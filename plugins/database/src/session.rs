//! An open database: its tables, the rows shown and the queries.

use crate::db::{Cell, Column, Database, MAX_CELL, MAX_COUNT, Object, Output, Query, Result, clip};
use crate::link::{DATA, Data, Link, QUERY, beside, column, error, icon, lock, muted, row};
use crate::server::Server;
use crate::sqlite::{self, Db, OpenError};
use serde_json::{Value, json};
use std::path::Path;
use std::thread;
use std::time::Duration;
use winc_plugin::{Host, Lease, number};

/// Options of a dropdown.
const MAX_OPTIONS: usize = 1000;
/// Characters kept of a name in a dropdown or a header.
const MAX_NAME: usize = 120;
/// Cells of a table node, header row included.
const MAX_CELLS: usize = 10_000;
/// Columns of a table node.
const MAX_COLUMNS: usize = 256;
/// Rows of a data page.
const MAX_ROWS: usize = 100;
/// Characters of a value on a data page.
const MAX_VALUE: usize = 120;
/// Characters of a table node. Winc shows none of a table with which its page takes more than
/// 1,000,000 characters.
const TABLE_TEXT: usize = 500_000;
/// The widest page, the space at each side of a cell and a usual character in logical pixels.
const PAGE: usize = 1136;
const CELL: usize = 13;
const CHARACTER: usize = 7;
/// Characters of a definition.
const MAX_DEFINITION: usize = 50_000;
/// Characters taken from an editor into the query field.
const MAX_SQL: usize = 100_000;
/// How long the text of the active document may take to arrive.
const EDITOR_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a remote file may take to arrive.
const READ_TIMEOUT: Duration = Duration::from_secs(300);

/// Where a database is.
pub enum Source {
    /// The parameters of the `winc/pageOpened` notification of a file.
    File(Value),
    Server {
        server: Server,
        /// The address as it was typed, or empty.
        typed: String,
    },
}

/// What an event asks for.
#[derive(PartialEq)]
enum Step {
    Nothing,
    /// Show the page with what changed.
    Show,
    /// Read everything again.
    Refresh,
    Run,
    Load,
}

pub struct Session {
    pub source: Source,
    db: Box<dyn Database>,
    /// Whether the database is a copy that lacks the write-ahead log of the original.
    partial: bool,
    /// Whether the database could not be opened again for the last event.
    failed: bool,
    objects: Vec<Object>,
    total: usize,
    object: usize,
    /// The columns of the object, or `None` before they are read.
    columns: Option<Vec<Column>>,
    /// 0 for no order, otherwise the shown column `sort - 1`.
    sort: usize,
    descending: bool,
    /// The filter applied to the rows.
    filter: String,
    offset: u64,
    /// The number of rows, or `None` before they are counted.
    count: Option<u64>,
    /// Counts the changes of the rows, each of which starts at the first row.
    region: u64,
    /// The statement put into the query field for the object.
    starter: String,
}

/// The message `key` with `{reason}` replaced by `e`.
pub fn reason(host: &Host, key: &str, e: impl ToString) -> String {
    host.messages().format(key, &[("reason", &e.to_string())])
}

/// Opens the file of a `winc/pageOpened` notification. A remote file is read through Winc.
fn open(link: &Link, p: &Value) -> Result<(Db, bool)> {
    let host = &link.host;
    let failed = |e: OpenError| match e {
        OpenError::NotSqlite => host.tr("notsqlite").to_owned(),
        OpenError::Io(e) => reason(host, "unreadable", e),
        OpenError::Sqlite(e) => reason(host, "error", e),
    };
    if let Some(path) = p["path"].as_str() {
        return Ok((Db::open(Path::new(path)).map_err(failed)?, false));
    }
    let remote = p["remote"].clone();
    if !remote.is_object() {
        return Err(host.tr("nofile").to_owned());
    }
    let reply = host.request(
        "winc/readFile",
        json!({"tab":link.tab,"remote":remote,"staged":true}),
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
    let partial = sqlite::wal(&bytes);
    Ok((Db::from_bytes(bytes).map_err(failed)?, partial))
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

/// A table node from `head` and `body`, its cells cut to fit [`TABLE_TEXT`] characters. An empty
/// last column of spaces, which do not wrap onto a second line, takes the rest of the width when
/// the text is narrower than the page.
fn table(head: Vec<String>, body: Vec<Vec<String>>) -> Value {
    let lengths: Vec<usize> = (head.iter())
        .chain(body.iter().flatten())
        .map(|t| t.chars().count())
        .collect();
    let cap = cell_cap(&lengths, TABLE_TEXT);
    let cut = |row: Vec<String>| -> Vec<String> { row.iter().map(|t| clip(t, cap)).collect() };
    let body: Vec<Vec<String>> = body.into_iter().map(cut).collect();
    let mut head = cut(head);
    let widest = |i: usize| {
        let cells = body.iter().chain([&head]).map(|row| row[i].chars().count());
        cells.max().unwrap_or_default()
    };
    let width: usize = (0..head.len())
        .map(|i| widest(i) * CHARACTER + 2 * CELL)
        .sum();
    if width < PAGE {
        head.push(" ".repeat(PAGE / 2));
    }
    json!({"type":"table","head":[head],"body":body})
}

/// Aligns the column `index` of a table node through its header, which the cells below follow.
fn align(table: &mut Value, index: usize, side: &str) {
    let cell = &mut table["head"][0][index];
    *cell = json!({"text":cell.take(),"align":side});
}

/// A table of rows, its columns of numbers aligned to the right.
fn records(head: Vec<String>, rows: Vec<Vec<Cell>>, max: usize, host: &Host) -> Value {
    let numbers: Vec<bool> = (0..head.len())
        .map(|i| {
            let mut texts = (rows.iter().filter_map(|row| match &row[i] {
                Cell::Null => None,
                Cell::Text(text) => Some(text.parse::<f64>().is_ok()),
                Cell::Blob(_) => Some(false),
            }))
            .peekable();
            texts.peek().is_some() && texts.all(|number| number)
        })
        .collect();
    let text = |cell| match cell {
        Cell::Null => "NULL".to_owned(),
        Cell::Text(text) if max < MAX_CELL => clip(&text.replace(['\n', '\r'], " "), max),
        Cell::Text(text) => text,
        Cell::Blob(bytes) => host
            .messages()
            .format("blob", &[("bytes", &grouped(bytes as u64))]),
    };
    let body = (rows.into_iter())
        .map(|row| row.into_iter().map(text).collect())
        .collect();
    let mut node = table(head, body);
    for (i, _) in numbers.iter().enumerate().filter(|(_, number)| **number) {
        align(&mut node, i, "right");
    }
    node
}

/// `n` with a comma between groups of three digits.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The rows of a data page with `columns` columns, which fit the cell limit with the header.
fn rows_for(columns: usize) -> usize {
    (MAX_CELLS / columns.clamp(1, MAX_COLUMNS) - 1).min(MAX_ROWS)
}

/// The number of rows, of which at most [`MAX_COUNT`] are counted.
fn rows_note(host: &Host, count: u64) -> String {
    let key = if count == 1 { "row" } else { "rows" };
    let more = if count > MAX_COUNT { "+" } else { "" };
    let count = grouped(count.min(MAX_COUNT)) + more;
    host.messages().format(key, &[("count", &count)])
}

/// The message `key` for a list that shows only `shown` of `total` items.
fn more(host: &Host, key: &str, shown: usize, total: usize) -> String {
    let (shown, total) = (grouped(shown as u64), grouped(total as u64));
    host.messages()
        .format(key, &[("shown", &shown), ("total", &total)])
}

impl Session {
    /// Opens `source` and reads its list of tables.
    pub fn open(link: &Link, source: Source) -> Result<Self> {
        let (db, partial) = Self::connect(link, &source)?;
        *lock(&link.stop) = Some(db.stop());
        let mut session = Self {
            source,
            db,
            partial,
            failed: false,
            objects: Vec::new(),
            total: 0,
            object: 0,
            columns: None,
            sort: 0,
            descending: false,
            filter: String::new(),
            offset: 0,
            count: None,
            region: 0,
            starter: String::new(),
        };
        session.list(link)?;
        Ok(session)
    }

    fn connect(link: &Link, source: &Source) -> Result<(Box<dyn Database>, bool)> {
        Ok(match source {
            Source::File(p) => {
                let (db, partial) = open(link, p)?;
                (Box::new(db), partial)
            }
            Source::Server { server, .. } => {
                let db = (server.connect()).map_err(|e| reason(&link.host, "connect.failed", e))?;
                (db, false)
            }
        })
    }

    /// Reads the list of tables and keeps the selected one if it still exists.
    fn list(&mut self, link: &Link) -> Result<()> {
        let (objects, total) =
            (self.db.objects(MAX_OPTIONS)).map_err(|e| reason(&link.host, "error", e))?;
        let same = |o: &Object| {
            (self.objects.get(self.object))
                .is_some_and(|old| (&old.schema, &old.name) == (&o.schema, &o.name))
        };
        let object = objects.iter().position(same);
        (self.objects, self.total) = (objects, total);
        self.columns = None;
        match object {
            Some(object) => self.object = object,
            None => self.select(link, 0),
        }
        Ok(())
    }

    fn select(&mut self, link: &Link, object: usize) {
        self.object = object;
        self.columns = None;
        self.sort = 0;
        self.filter.clear();
        let mut shown = link.shown();
        shown.structure = None;
        shown.filter.clear();
        shown.filter_id += 1;
        drop(shown);
        self.rewind(link);
        self.count = None;
    }

    /// Goes to the first row after a change of the rows.
    fn rewind(&mut self, link: &Link) {
        self.offset = 0;
        self.turn(link);
    }

    /// Reads another page of rows, with the text in the filter field.
    fn turn(&mut self, link: &Link) {
        self.region += 1;
        let mut shown = link.shown();
        shown.data = None;
        if self.filter != shown.filter {
            self.filter = shown.filter.clone();
            self.offset = 0;
            self.count = None;
        }
    }

    /// Opens a file again, whose content or place on the disk may have changed, and a server
    /// whose connection has ended.
    fn reopen(&mut self, link: &Link, refresh: bool) -> Result<()> {
        let stale = match &self.source {
            Source::File(p) => refresh || p["path"].is_string(),
            Source::Server { .. } => self.failed || !self.db.alive(),
        };
        if stale {
            let (db, partial) = Self::connect(link, &self.source)?;
            let old = std::mem::replace(&mut self.db, db);
            // Closing a connection waits for the server, which may not answer any more.
            thread::spawn(move || drop(old));
            self.partial = partial;
            *lock(&link.stop) = Some(self.db.stop());
        }
        if refresh || self.failed {
            self.count = None;
            let mut shown = link.shown();
            (shown.data, shown.structure) = (None, None);
            if self.failed {
                shown.result.clear();
                shown.note.clear();
            }
        }
        if stale || refresh {
            self.list(link)?;
        }
        Ok(())
    }

    /// Handles an event.
    pub fn handle(&mut self, link: &Link, number: u64, method: &str, p: &Value) {
        let step = self.event(link, method, p);
        if step == Step::Nothing {
            return;
        }
        if step == Step::Load {
            self.load(link);
            return self.render(link, number);
        }
        let opened = self.reopen(link, step == Step::Refresh);
        self.failed = opened.is_err();
        if let Err(text) = opened {
            let node = vec![error(&text)];
            let mut shown = link.shown();
            if shown.view == QUERY {
                (shown.result, shown.note) = (node.clone(), String::new());
            }
            shown.data = Some(Data {
                body: node.clone(),
                ..Default::default()
            });
            shown.structure = Some(node);
        } else if step == Step::Run {
            self.run(link, number);
        }
        self.render(link, number);
    }

    fn event(&mut self, link: &Link, method: &str, p: &Value) -> Step {
        let id = p["id"].as_str().unwrap_or_default();
        let index = p["value"].as_u64().unwrap_or_default() as usize;
        match (method, id) {
            ("winc/change", "object") if index < self.objects.len() => self.select(link, index),
            ("winc/change", "sort") if index <= 2 * MAX_COLUMNS => {
                self.sort = index.div_ceil(2);
                self.descending = index > 0 && index.is_multiple_of(2);
                self.rewind(link);
            }
            ("winc/change", "page") => {
                let rows = self.page_rows();
                self.offset = (self.first_page() + index as u64) * rows;
                self.turn(link);
            }
            ("winc/click", "prev") => {
                self.offset = self.offset.saturating_sub(self.page_rows());
                self.turn(link);
            }
            ("winc/click", "next") => {
                self.offset += self.page_rows();
                self.turn(link);
            }
            ("winc/change", "view") => {
                let shown = link.shown();
                let known = match shown.view {
                    DATA => shown.data.is_some(),
                    QUERY => true,
                    _ => shown.structure.is_some(),
                };
                if known {
                    return Step::Nothing;
                }
            }
            ("winc/click", "refresh") => return Step::Refresh,
            ("winc/click", "load") => return Step::Load,
            ("winc/click", "run") => return Step::Run,
            ("winc/submit", id) if id.starts_with("sql-") => return Step::Run,
            ("winc/submit", id) if id.starts_with("filter-") => self.rewind(link),
            _ => return Step::Nothing,
        }
        Step::Show
    }

    /// Reads what the open tab lacks and shows the page.
    pub fn render(&mut self, link: &Link, number: u64) {
        if let Some(object) = self.objects.get(self.object) {
            let starter = format!("SELECT *\nFROM {}", self.db.name(object));
            let mut shown = link.shown();
            if shown.sql == self.starter && starter != self.starter {
                shown.sql.clone_from(&starter);
                shown.sql_id += 1;
                shown.result.clear();
                shown.note.clear();
            }
            self.starter = starter;
        } else {
            let mut shown = link.shown();
            shown.data = Some(Data {
                unsearchable: true,
                ..Default::default()
            });
            shown.structure = Some(Default::default());
        }
        let shown = link.shown();
        let (view, data, structure) = (shown.view, shown.data.is_some(), shown.structure.is_some());
        drop(shown);
        if view == DATA && !data {
            let data = self.data(link, number);
            link.shown().data = Some(data);
        } else if view != DATA && view != QUERY && !structure {
            let structure = self.structure(link, number);
            link.shown().structure = Some(structure);
        }
        let head = self.head(link);
        link.shown().head = head;
        link.browse();
    }

    /// The dropdown with the tables and the buttons for the whole database.
    fn head(&mut self, link: &Link) -> Vec<Value> {
        let host = &link.host;
        let mut head = Vec::new();
        if self.objects.is_empty() {
            let mut text = host.tr("empty").to_owned();
            let databases = self.db.databases().unwrap_or_default();
            if !databases.is_empty() {
                let names = clip(&databases.join(", "), MAX_NAME);
                text = (host.messages()).format("empty.server", &[("names", &names)]);
            }
            head.push(beside(&text));
        } else {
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
            let tooltip = if self.total > options.len() {
                more(host, "more", options.len(), self.total)
            } else {
                host.tr("object").to_owned()
            };
            // The box takes the free width, so a long name keeps the buttons in the row.
            let select = json!({"type":"select","id":"object","compact":true,"icon":"winc:database",
                "tooltip":tooltip,"options":options,"value":self.object});
            head.push(column(0, json!([select])));
        }
        head.push(icon("refresh", "winc:refresh", host.tr("refresh")));
        if matches!(self.source, Source::Server { .. }) {
            head.push(icon("disconnect", "icons/plug.svg", host.tr("disconnect")));
        }
        head
    }

    /// The node for a statement that failed or was cancelled.
    fn failure(link: &Link, number: u64, e: &str) -> Value {
        if link.cancelled(number) {
            muted(link.host.tr("cancelled"))
        } else {
            error(&reason(&link.host, "error", e))
        }
    }

    fn read_columns(&mut self) -> Result<()> {
        if self.columns.is_none() {
            self.columns = Some(self.db.columns(&self.objects[self.object])?);
        }
        Ok(())
    }

    fn page_rows(&self) -> u64 {
        let columns = self.columns.as_ref().map_or(0, Vec::len);
        rows_for(columns.min(MAX_COLUMNS)) as u64
    }

    /// The page behind the first option of the dropdown, which does not hold all of a large table.
    fn first_page(&self) -> u64 {
        (self.offset / self.page_rows()).saturating_sub(MAX_OPTIONS as u64 / 2)
    }

    fn data(&mut self, link: &Link, number: u64) -> Data {
        let host = &link.host;
        let mut data = Data {
            region: self.region,
            ..Default::default()
        };
        if let Err(e) = self.read_columns() {
            data.body.push(Self::failure(link, number, &e));
            return data;
        }
        let limit = self.page_rows();
        let columns = self.columns.as_deref().unwrap_or_default();
        let shown: Vec<&Column> = columns.iter().take(MAX_COLUMNS).collect();
        let searched: Vec<&Column> = columns.iter().filter(|c| !c.binary()).collect();
        let mut keys: Vec<&Column> = columns.iter().filter(|c| c.key > 0).collect();
        keys.sort_by_key(|c| c.key);
        if self.sort > shown.len() {
            self.sort = 0;
        }
        let sort = self.sort.checked_sub(1).and_then(|i| shown.get(i));
        let query = Query {
            object: &self.objects[self.object],
            columns: &shown,
            searched: &searched,
            filter: &self.filter,
            sort: sort.map(|c| (*c, self.descending)),
            keys: &keys,
        };
        data.unsearchable = searched.is_empty();
        let names: Vec<String> = shown.iter().map(|c| clip(&c.name, MAX_NAME)).collect();
        let mut sorts = vec![host.tr("sort").to_owned()];
        sorts.extend((names.iter()).flat_map(|name| [format!("{name} ↑"), format!("{name} ↓")]));
        let value = match self.sort {
            0 => 0,
            n => 2 * n - 1 + usize::from(self.descending),
        };
        data.sort = Some(json!({"type":"select","id":"sort","compact":true,
            "tooltip":host.tr("sort"),"options":sorts,"value":value}));

        let mut fetched = self.db.rows(&query, self.offset, limit + 1);
        if self.offset > 0 && fetched.as_ref().is_ok_and(Vec::is_empty) {
            // The rows of this page are gone. The last page takes its place.
            fetched = self.db.count(&query).and_then(|count| {
                self.count = Some(count);
                self.offset = count.saturating_sub(1).min(self.offset - 1) / limit * limit;
                self.db.rows(&query, self.offset, limit + 1)
            });
        }
        let mut rows = match fetched {
            Ok(rows) => rows,
            Err(e) => {
                data.body.push(Self::failure(link, number, &e));
                Vec::new()
            }
        };
        let next = rows.len() as u64 > limit;
        rows.truncate(limit as usize);
        let end = self.offset + rows.len() as u64;
        if data.body.is_empty() {
            if !next {
                self.count = Some(end);
            } else if self.count.is_none_or(|n| n <= end && n <= MAX_COUNT) {
                // The rows stay without a total when counting fails or is cancelled.
                self.count = self.db.count(&query).ok();
            }
            let mut notes: Vec<String> =
                self.count.map(|n| rows_note(host, n)).into_iter().collect();
            if columns.len() > shown.len() {
                notes.push(more(host, "more.columns", shown.len(), columns.len()));
            }
            if self.partial {
                notes.push(host.tr("partial").to_owned());
            }
            data.note = notes.join(" · ");
            let mut head = names;
            if let Some(name) = self.sort.checked_sub(1).and_then(|i| head.get_mut(i)) {
                name.push_str(if self.descending { " ↓" } else { " ↑" });
            }
            data.body.push(records(head, rows, MAX_VALUE, host));
        }
        if self.offset > 0 || next {
            let known = self.count.map_or(0, |count| count.div_ceil(limit));
            let page = self.offset / limit;
            let pages = known.max(page + 1 + u64::from(next));
            let first = self.first_page();
            let options: Vec<String> = (first..pages.min(first + MAX_OPTIONS as u64))
                .map(|page| {
                    let last = match self.count {
                        Some(count) if page + 1 == known && count <= MAX_COUNT => count,
                        _ => (page + 1) * limit,
                    };
                    format!("{}–{}", grouped(page * limit + 1), grouped(last))
                })
                .collect();
            let mut previous = icon("prev", "icons/previous.svg", host.tr("prev"));
            previous["disabled"] = (self.offset == 0).into();
            let mut following = icon("next", "icons/next.svg", host.tr("next"));
            following["disabled"] = (!next).into();
            data.pager = vec![
                json!({"type":"select","id":"page","compact":true,"opens":"up","tooltip":host.tr("page"),
                    "options":options,"value":page - first}),
                previous,
                following,
            ];
        }
        data
    }

    /// The columns on the left, the indexes and the statements that define the object on the right.
    fn structure(&mut self, link: &Link, number: u64) -> Vec<Value> {
        let host = &link.host;
        if let Err(e) = self.read_columns() {
            return vec![Self::failure(link, number, &e)];
        }
        let columns = self.columns.as_deref().unwrap_or_default();
        let object = &self.objects[self.object];
        let check = |set| if set { "✓" } else { "" }.to_owned();
        let texts = |keys: &[&str]| keys.iter().map(|k| host.tr(k).to_owned()).collect();

        let rows = MAX_CELLS / 6 - 1;
        let single = columns.iter().filter(|c| c.key > 0).count() == 1;
        let body = (columns.iter().take(rows))
            .map(|c| {
                vec![
                    clip(&c.name, MAX_NAME),
                    c.kind.clone(),
                    check(c.not_null),
                    c.default.clone().unwrap_or_default(),
                    if c.key > 0 && !single {
                        c.key.to_string()
                    } else {
                        check(c.key > 0)
                    },
                ]
            })
            .collect();
        let head = texts(&["column", "type", "notnull", "default", "key"]);
        let mut node = table(head, body);
        align(&mut node, 2, "center");
        align(&mut node, 4, "center");
        let mut fields = vec![node];
        if columns.len() > rows {
            fields.push(muted(&more(host, "more", rows, columns.len())));
        }

        let mut right = match self.db.indexes(object, MAX_CELLS / 4 - 1) {
            Ok((indexes, _)) if indexes.is_empty() => vec![muted(host.tr("indexes.none"))],
            Ok((indexes, total)) => {
                let shown = indexes.len();
                let body = (indexes.into_iter())
                    .map(|i| vec![i.name, check(i.unique), i.columns.join(", ")])
                    .collect();
                let head = texts(&["index", "unique", "columns"]);
                let mut node = table(head, body);
                align(&mut node, 1, "center");
                let mut nodes = vec![node];
                if total > shown {
                    nodes.push(muted(&more(host, "more", shown, total)));
                }
                nodes
            }
            Err(e) => vec![Self::failure(link, number, &e)],
        };

        right.extend(match self.db.sql(object) {
            Ok(statements) if statements.is_empty() => Vec::new(),
            Ok(statements) => {
                let sql = (statements.join(";\n\n") + ";").replace('\r', "");
                let sql = clip(&sql, MAX_DEFINITION);
                let mut fence = "```".to_owned();
                while sql.contains(&fence) {
                    fence.push('`');
                }
                vec![json!({"type":"markdown","source":format!("{fence}sql\n{sql}\n{fence}")})]
            }
            Err(e) => vec![Self::failure(link, number, &e)],
        });
        vec![row(
            12,
            json!([column(12, json!(fields)), column(12, json!(right))]),
        )]
    }

    /// Runs the text of the query field.
    fn run(&mut self, link: &Link, number: u64) {
        let host = &link.host;
        let sql = link.shown().sql.clone();
        let mut note = String::new();
        let result = if sql.trim().is_empty() {
            Vec::new()
        } else {
            match self.db.run(&sql, MAX_ROWS + 1) {
                Err(e) => vec![Self::failure(link, number, &e)],
                Ok(None) => vec![error(host.tr("query.readonly"))],
                Ok(Some(Output { columns, mut rows })) => {
                    let shown = columns.len().min(MAX_COLUMNS);
                    let limit = rows_for(shown);
                    note = if rows.len() > limit {
                        (host.messages()).format("rows.first", &[("count", &limit.to_string())])
                    } else {
                        rows_note(host, rows.len() as u64)
                    };
                    rows.truncate(limit);
                    if columns.len() > shown {
                        note.push_str(" · ");
                        note.push_str(&more(host, "more.columns", shown, columns.len()));
                        rows.iter_mut().for_each(|row| row.truncate(shown));
                    }
                    let head = columns[..shown].iter().map(|c| clip(c, MAX_NAME)).collect();
                    vec![records(head, rows, MAX_CELL, host)]
                }
            }
        };
        let mut shown = link.shown();
        (shown.result, shown.note) = (result, note);
    }

    /// Puts the SQL of the last used text document into the query field.
    fn load(&mut self, link: &Link) {
        let loaded = editor_text(&link.host);
        let mut shown = link.shown();
        shown.note.clear();
        shown.result = match loaded {
            Ok(text) => {
                shown.sql = text;
                shown.sql_id += 1;
                Vec::new()
            }
            Err(text) => vec![error(&text)],
        };
    }
}

/// The selection in the last used text document, or without one the statement at the cursor.
fn editor_text(host: &Host) -> Result<String> {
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
        let end = rest.char_indices().nth(column);
        Some(start + end.map_or(rest.len(), |(i, _)| i))
    };
    let text = match (at(&selection["start"]), at(&selection["end"])) {
        (Some(start), Some(end)) if start < end => &text[start..end],
        (Some(cursor), _) => statement(text, cursor),
        _ => text,
    };
    if text.chars().count() > MAX_SQL {
        let max = grouped(MAX_SQL as u64);
        return Err(host.messages().format("load.long", &[("max", &max)]));
    }
    // A code field does not take carriage returns.
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// The lines of `text` around `cursor` between two lines that end with a semicolon. Below the last
/// statement it is that one.
fn statement(text: &str, cursor: usize) -> &str {
    let (mut start, mut end, mut last) = (0, 0, text);
    for line in text.split_inclusive('\n') {
        end += line.len();
        if line.trim_end().ends_with(';') {
            last = text[start..end].trim();
            if end > cursor {
                return last;
            }
            start = end;
        }
    }
    match text[start..].trim() {
        "" => last,
        rest => rest,
    }
}
