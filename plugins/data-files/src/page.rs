//! The preview page: a search field, the tree and the details of the selected value.

use crate::branch::Grid;
use crate::infer::{self, Hint};
use crate::open::{Open, STEP};
use crate::outline::Outline;
use crate::read;
use crate::value::{Kind, Node, Path, Seg, one_line, show};
use crate::write::{self, Unfit};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use jsonpath_rust::query::js_path;
use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};
use winc_plugin::{Call, Fault, Handler, Host, Reply, RpcError};

/// How long a document must be left alone before it is read again.
const SETTLE: Duration = Duration::from_millis(150);
/// The pause in typing after which a JSONPath without results is shown as such.
const TYPING: Duration = Duration::from_millis(600);
const FILE_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a page waits for what the last page of its document keeps.
const KEPT_TIMEOUT: Duration = Duration::from_secs(1);
/// The thread of a tab descends into nested values.
const STACK: usize = 64 << 20;
/// Logical pixels of a page when Winc does not tell them.
const WIDTH: usize = 240;
/// The least width of a page with the whole toolbar on one line, and with a button for each view
/// in it.
const ONE_LINE: usize = 420;
const VIEW_BUTTONS: usize = 540;
/// Rows on the page.
pub const MAX_ROWS: usize = 900;
/// Characters of a value in a row.
const MAX_CELL: usize = 60;
/// The most columns of a row that its name leaves to the value, and the least for the members of a
/// closed container.
const VALUE: usize = 12;
/// Characters of the path of a search result.
const MAX_PATH: usize = 500;
/// Characters of a value in the details. As Markdown it takes less than the 256 KiB that Winc
/// shows.
const MAX_VALUE: usize = 87_000;
/// Bytes of JSON written for the details. A column takes at most three.
const MAX_JSON: usize = MAX_VALUE * 3;
/// Characters of a code block.
const MAX_CODE: usize = 2000;
/// Values copied from the search results into the details.
const MAX_COPIED: usize = 20_000;
/// Different values listed for one field, and places listed for one value.
const MAX_GROUPS: usize = 50;
const MAX_PLACES: usize = 20;
/// Bytes of JSON used as a grouping key for one related value.
const MAX_GROUP_KEY: usize = 64 * 1024;
/// Complexity limits for JSONPath queries.
const MAX_QUERY: usize = 1024;
const MAX_DESCENT: usize = 2;
const MAX_WILDCARDS: usize = 4;
/// Bytes of a file that Winc writes.
const MAX_FILE: usize = 16 << 20;
/// How long after an action Winc still opens a file.
const OPEN_TIME: Duration = Duration::from_secs(4);
/// Bytes of a file sent in one message.
const CHUNK: usize = 512 << 10;
/// Columns side by side, and the characters on a line of one.
const COLUMNS: usize = 2;
const NARROW: usize = 38;
const COLUMN_HEIGHT: usize = 434;
/// The height of the details, above which they scroll.
const INFO_HEIGHT: usize = 300;
/// What stands for a value that is hidden.
const HIDDEN: &str = "••••••";
/// Characters of the members shown beside a closed container.
const MAX_PEEK: usize = 60;
const FORMATS: [&str; 4] = ["JSON", "YAML", "TOML", "CSV"];
/// Members whose value tells the items of a list apart.
const TITLES: [&str; 6] = ["name", "title", "label", "id", "key", "type"];

/// A text document that Winc sent.
#[derive(Default)]
struct Doc {
    name: String,
    /// `path` and `remote`, as Winc names the file.
    place: Value,
    language: String,
    text: String,
}

type Docs = Arc<Mutex<HashMap<u64, Doc>>>;

/// What a page keeps of a document until it is shown again.
struct Kept {
    open: Open,
    selected: Option<Path>,
    columns: bool,
}

/// An open page.
struct Tab {
    document: u64,
    events: Sender<(String, Value)>,
    kept: Receiver<Kept>,
}

#[derive(Default)]
struct State {
    docs: Docs,
    tabs: HashMap<u64, Tab>,
    /// Where the last closed page of each document sends what it keeps.
    closed: HashMap<u64, Receiver<Kept>>,
    /// The tab of the outline.
    outline: Option<(u64, Sender<(String, Value)>)>,
    /// The current tab of the editor as Winc described it.
    editor: Value,
}

#[derive(Default)]
pub struct Plugin {
    state: Mutex<State>,
}

/// The value of `mutex`, also after a panic while it was locked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The byte offset of a line and column that both start at 1.
fn offset(text: &str, place: &Value) -> Option<usize> {
    let line = place["line"].as_u64()? as usize;
    let start = match line.checked_sub(1)? {
        0 => 0,
        n => text.match_indices('\n').nth(n - 1)?.0 + 1,
    };
    let row = text[start..].split('\n').next()?;
    let column = (place["column"].as_u64()? as usize).checked_sub(1)?;
    let mut chars = row.char_indices().map(|(i, _)| i).chain([row.len()]);
    Some(start + chars.nth(column)?)
}

impl Doc {
    fn open(p: &Value) -> Self {
        let text = |key: &str| p[key].as_str().unwrap_or_default().to_owned();
        Self {
            name: text("name"),
            place: json!({"path":p["path"],"remote":p["remote"]}),
            language: text("language"),
            text: text("text"),
        }
    }

    fn change(&mut self, p: &Value) {
        if let Some(text) = p["text"].as_str() {
            self.text = text.to_owned();
        }
        for change in p["changes"].as_array().into_iter().flatten() {
            let start = offset(&self.text, &change["start"]);
            let end = offset(&self.text, &change["end"]);
            if let (Some(start), Some(end)) = (start, end)
                && start <= end
            {
                let text = change["text"].as_str().unwrap_or_default();
                self.text.replace_range(start..end, text);
            }
        }
    }
}

impl Handler for Plugin {
    fn notify(&self, host: &Host, method: &str, p: Value) {
        let mut state = lock(&self.state);
        match method {
            "winc/documentOpened" | "winc/documentChanged" | "winc/documentClosed" => {
                let Some(id) = p["document"].as_u64() else {
                    return;
                };
                {
                    let mut docs = lock(&state.docs);
                    match method {
                        "winc/documentOpened" => drop(docs.insert(id, Doc::open(&p))),
                        "winc/documentClosed" => drop(docs.remove(&id)),
                        _ => {
                            if let Some(doc) = docs.get_mut(&id) {
                                doc.change(&p);
                            }
                        }
                    }
                }
                for tab in state.tabs.values().filter(|tab| tab.document == id) {
                    let _ = tab.events.send((method.to_owned(), Value::Null));
                }
            }
            "winc/activeEditorChanged" | "winc/selectionChanged" => {
                if let Some((_, events)) = &state.outline {
                    let _ = events.send((method.to_owned(), p.clone()));
                }
                if method == "winc/activeEditorChanged" {
                    state.editor = p;
                }
            }
            "winc/pageOpened" if p["page"] == "outline" => {
                let Some(tab) = p["tab"].as_u64() else { return };
                let (events, received) = channel();
                state.outline = Some((tab, events));
                let outline = Outline::new(Link::new(host, &p, tab));
                let editor = state.editor.clone();
                let _ = (thread::Builder::new().stack_size(STACK))
                    .spawn(move || outline.run(&editor, received));
            }
            "winc/pageOpened" => {
                let (Some(tab), Some(document)) =
                    (p["tab"].as_u64(), p["preview"]["document"].as_u64())
                else {
                    return;
                };
                let (events, received) = channel();
                let (keep, kept) = channel();
                let entry = Tab {
                    document,
                    events,
                    kept,
                };
                state.tabs.insert(tab, entry);
                let last = state.closed.remove(&document);
                let mut view = View {
                    link: Link::new(host, &p, tab),
                    width: pixels(&p["width"]),
                    docs: state.docs.clone(),
                    document,
                    data: Data::default(),
                    open: Open::default(),
                    query: String::new(),
                    typed: None,
                    hits: Hits::default(),
                    shown: STEP,
                    selected: None,
                    second: false,
                    section: None,
                    columns: false,
                    group: None,
                    rows: Vec::new(),
                    problem: None,
                    note: None,
                };
                let _ = thread::Builder::new().stack_size(STACK).spawn(move || {
                    if let Some(Ok(kept)) = last.map(|last| last.recv_timeout(KEPT_TIMEOUT)) {
                        view.open = kept.open;
                        view.selected = kept.selected;
                        view.columns = kept.columns;
                    }
                    let _ = keep.send(view.run(received));
                });
            }
            "winc/pageClosed" => {
                let id = p["tab"].as_u64();
                if let Some(tab) = id.and_then(|id| state.tabs.remove(&id)) {
                    state.closed.insert(tab.document, tab.kept);
                } else if state.outline.as_ref().map(|(tab, _)| *tab) == id {
                    state.outline = None;
                }
            }
            _ => {
                let Some(id) = p["tab"].as_u64() else { return };
                let outline = state.outline.as_ref().filter(|(tab, _)| *tab == id);
                let tab = state.tabs.get(&id).map(|tab| &tab.events);
                if let Some(events) = tab.or(outline.map(|(_, events)| events)) {
                    let _ = events.send((method.to_owned(), p));
                }
            }
        }
    }

    fn request(&self, _: &Host, _: &mut Call) -> Reply {
        Err(Fault::Method.into())
    }
}

/// Sends the parts of a page that changed.
pub struct Link {
    pub host: Host,
    pub page: String,
    pub tab: u64,
    /// The hash of each part as Winc has it.
    sent: HashMap<&'static str, u64>,
}

impl Link {
    /// The page `tab` that `p` describes.
    fn new(host: &Host, p: &Value, tab: u64) -> Self {
        Self {
            host: host.clone(),
            page: p["page"].as_str().unwrap_or_default().to_owned(),
            tab,
            sent: HashMap::new(),
        }
    }

    pub fn render(&mut self, nodes: Value) {
        self.sent.clear();
        self.host.notify(
            "winc/render",
            json!({"page":self.page,"tab":self.tab,"width":"wide","nodes":nodes}),
        );
    }

    fn update(&mut self, id: &'static str, node: Value) {
        let mut hasher = DefaultHasher::new();
        node.to_string().hash(&mut hasher);
        let hash = hasher.finish();
        if self.sent.insert(id, hash) != Some(hash) {
            self.host.notify(
                "winc/update",
                json!({"page":self.page,"tab":self.tab,"id":id,"node":node}),
            );
        }
    }
}

/// The document as it was last read.
#[derive(Default)]
struct Data {
    name: String,
    place: Value,
    /// Whether the values are hidden until they are selected.
    secret: bool,
    /// `None` before the first text that could be read.
    root: Option<Node>,
}

/// What a search found.
#[derive(Default)]
struct Hits {
    paths: Vec<Path>,
    total: usize,
    /// Whether the search is a JSONPath that cannot be read.
    invalid: bool,
}

#[derive(Clone)]
pub enum Row {
    Value(Path),
    /// Shows more children of the container, or more results.
    More(Path),
    /// Shows the children of the container before the first one shown.
    Before(Path),
}

struct View {
    link: Link,
    /// Logical pixels of the page.
    width: usize,
    docs: Docs,
    document: u64,
    data: Data,
    open: Open,
    query: String,
    /// A JSONPath without results that waits for a pause in typing.
    typed: Option<String>,
    hits: Hits,
    /// How many search results are shown.
    shown: usize,
    /// `None` while the details describe all search results.
    selected: Option<Path>,
    /// Whether the second tab of the details of a single value is open.
    second: bool,
    /// The open section of the details of a container.
    section: Option<u64>,
    /// Whether columns replace the tree.
    columns: bool,
    /// The open group of values of the same field.
    group: Option<usize>,
    rows: Vec<Row>,
    /// Why the document has no values or not the current ones, and whether it is an error.
    problem: Option<(String, bool)>,
    /// What the last action has to say, in the same form. Hides `problem`.
    note: Option<(String, bool)>,
}

/// The columns that `text` takes.
fn columns(text: &str) -> usize {
    text.chars().map(width).sum()
}

/// `text` cut to `max` columns.
pub fn clip(text: &str, max: usize) -> String {
    let (mut used, mut cut) = (0, 0);
    for (end, c) in text.char_indices() {
        if used < max {
            cut = end;
        }
        used += width(c);
        if used > max {
            return format!("{}…", &text[..cut]);
        }
    }
    text.to_owned()
}

/// `key` as a row shows it.
pub fn named(key: &str, max: usize) -> String {
    match key {
        "" => "\"\"".to_owned(),
        _ => clip(&one_line(key), max),
    }
}

/// The columns that `c` takes in a monospaced font, where CJK characters and emoji take two.
fn width(c: char) -> usize {
    1 + usize::from(c >= '\u{1100}' && !('\u{2000}'..'\u{2e80}').contains(&c))
}

pub fn muted(text: impl Into<String>) -> Value {
    json!({"type":"text","muted":true,"text":text.into()})
}

fn button(host: &Host, id: &str, icon: &str) -> Value {
    json!({"type":"button","id":id,"icon":icon,"compact":true,"text":host.tr(id)})
}

/// A block of text that can be selected.
fn code(text: &str, language: &str) -> Value {
    let text = clip(&text.replace("\r\n", "\n"), MAX_VALUE);
    if text.chars().count() <= MAX_CODE {
        return json!({"type":"code","text":text,"language":language});
    }
    let ticks = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(ticks.max(2) + 1);
    json!({"type":"markdown","source":format!("{fence}{language}\n{text}\n{fence}")})
}

/// The text on one line that tells the object `node` apart from others. In XML it may be an
/// attribute, and otherwise is the first one.
pub fn title(node: &Node) -> Option<String> {
    let plain = |n: &&Node| matches!(n.kind, Kind::Text(_) | Kind::Number(_));
    let title = TITLES.iter().find_map(|key| {
        let member = node.member(key);
        let member = member.or_else(|| node.member(&format!("@{key}")));
        member.filter(plain)
    });
    let title = title.or_else(|| {
        let Kind::Map(members) = &node.kind else {
            return None;
        };
        let mut own =
            (members.iter()).filter(|(key, _)| key.starts_with('@') && !key.starts_with("@xmlns"));
        own.next().map(|(_, node)| node).filter(plain)
    });
    Some(write::plain(title?).replace(['\n', '\r'], " "))
}

/// The colored text of `node` on one line.
fn cell(node: &Node, max: usize) -> Vec<Value> {
    let mut spans = Vec::new();
    match &node.kind {
        Kind::Text(text) => {
            let max = max.saturating_sub(2);
            if let Some(color) = infer::color(text)
                && max >= text.len() + 3
            {
                spans.push(json!({"text":"\u{a0}\u{a0}","bg":color}));
                spans.push(json!({"text":" "}));
            }
            let quoted = Value::from(clip(text, max)).to_string();
            let quoted = format!("\"{}\"", clip(&quoted[1..quoted.len() - 1], max));
            spans.push(json!({"text":quoted,"fg":"ansi:green"}));
        }
        Kind::Number(n) => spans.push(json!({"text":clip(n, max),"fg":"ansi:blue"})),
        Kind::Null | Kind::Bool(_) => {
            spans.push(json!({"text":write::plain(node),"fg":"ansi:magenta"}));
        }
        Kind::List(items) => spans.push(json!({"text":format!("[{}]", items.len()),"dim":true})),
        Kind::Map(members) => {
            spans.push(json!({"text":format!("{{{}}}", members.len()),"dim":true}));
            if let Some(title) = title(node) {
                let title = clip(&title, max.saturating_sub(4).min(40));
                spans.push(json!({"text":format!("  {title}")}));
            }
        }
    }
    spans
}

/// The first members of the container `node` on one line.
fn peek(node: &Node, max: usize) -> String {
    let mut text = String::new();
    for (seg, child) in node.children() {
        if !text.is_empty() {
            text.push_str(", ");
        }
        if let Seg::Key(key) = &seg {
            text.push_str(&format!("{}: ", named(key, max)));
        }
        match &child.kind {
            Kind::Text(value) => text.push_str(&Value::from(clip(value, 24)).to_string()),
            Kind::List(items) => text.push_str(&format!("[{}]", items.len())),
            Kind::Map(members) => text.push_str(&format!("{{{}}}", members.len())),
            _ => text.push_str(&write::plain(child)),
        }
        if text.chars().count() > max {
            break;
        }
    }
    clip(&text, max)
}

/// Whether the values at `path` can be compared across the items of a list.
fn repeats(path: &[Seg]) -> bool {
    path.iter().any(|seg| matches!(seg, Seg::Index(_)))
}

/// Calls `found` with every value at `path`, where an index stands for all items.
/// A place without the value counts as `None`.
fn related<'a>(
    node: &'a Node,
    path: &[Seg],
    at: &mut Path,
    found: &mut dyn FnMut(&Path, Option<&'a Node>),
) {
    let Some((seg, rest)) = path.split_first() else {
        return found(at, Some(node));
    };
    let steps = match (seg, &node.kind) {
        (Seg::Index(_), Kind::List(items)) => (0..items.len()).map(Seg::Index).collect(),
        (Seg::Key(_), _) => vec![seg.clone()],
        _ => return found(at, None),
    };
    for step in steps {
        let child = node.step(&step);
        at.push(step);
        match child {
            Some(child) => related(child, rest, at, found),
            None => found(at, None),
        }
        at.pop();
    }
}

/// Calls `found` with the values that `matches` accepts.
fn search<'a>(
    node: &'a Node,
    at: &mut Path,
    found: &mut dyn FnMut(&Path, &'a Node),
    matches: &dyn Fn(Option<&Seg>, &Node) -> bool,
) {
    if matches(at.last(), node) {
        found(at, node);
    }
    for (seg, child) in node.children() {
        at.push(seg);
        search(child, at, found, matches);
        at.pop();
    }
}

/// Whether `query` is a JSONPath and not a text such as `$ref`.
fn is_path(query: &str) -> bool {
    query == "$" || query.starts_with("$.") || query.starts_with("$[")
}

/// Calls `found` with the values that `query` finds. Returns `false` when it cannot be read.
fn find<'a>(root: &'a Node, query: &str, found: &mut dyn FnMut(&Path, &'a Node)) -> bool {
    if is_path(query) {
        if query.len() > MAX_QUERY
            || query.matches("..").count() > MAX_DESCENT
            || query.matches('*').count() > MAX_WILDCARDS
        {
            return false;
        }
        let Ok(hits) = js_path(query, root) else {
            return false;
        };
        let hits: HashSet<*const Node> = hits.into_iter().map(|r| r.val as *const _).collect();
        search(root, &mut Path::new(), found, &|_, node| {
            hits.contains(&(node as *const _))
        });
        return true;
    }
    let Some(pattern) = pattern(query) else {
        return false;
    };
    search(root, &mut Path::new(), found, &|seg, node| {
        let key = matches!(seg, Some(Seg::Key(key)) if pattern.is_match(key));
        key || match &node.kind {
            Kind::Text(text) => pattern.is_match(text),
            Kind::List(_) | Kind::Map(_) => false,
            _ => pattern.is_match(&write::plain(node)),
        }
    });
    true
}

/// `nodes` as a list, or `None` when they hold more than `max` values.
fn copied<'a>(nodes: impl Iterator<Item = &'a Node>, max: usize) -> Option<Node> {
    let mut left = max;
    let mut items = Vec::new();
    for node in nodes {
        left = left.checked_sub(read::size(node))?;
        items.push(node.clone());
    }
    Some(Kind::List(items).into())
}

fn pattern(query: &str) -> Option<Regex> {
    RegexBuilder::new(&regex::escape(query))
        .case_insensitive(true)
        .build()
        .ok()
}

/// What `problem` is and where.
pub fn explain(host: &Host, problem: &read::Problem) -> String {
    let messages = host.messages();
    let detail = match problem.key {
        "problem.repeated" => clip(&one_line(&problem.detail), MAX_CELL),
        _ => clip(&problem.detail, MAX_CODE),
    };
    let reason = messages.format(problem.key, &[("detail", &detail)]);
    let (line, column) = problem.at;
    let args = [
        ("line", &*line.to_string()),
        ("column", &*column.to_string()),
        ("reason", &*reason),
    ];
    messages.format("problem", &args)
}

/// Puts the picture of the row number `row` beside its name, the last of `rows`.
fn beside(
    grid: Grid,
    row: usize,
    node: Option<&Node>,
    open: Option<bool>,
    lines: &[bool],
    rows: &mut [Value],
) {
    if let Some(last) = rows.last_mut() {
        *last = grid.row(row, node, open, lines, last.take());
    }
}

/// The width of a page in logical pixels as Winc tells it, or a narrow one.
pub fn pixels(width: &Value) -> usize {
    width.as_f64().map_or(WIDTH, |width| width as usize)
}

/// Whether `place` names a file.
pub fn is_file(place: &Value) -> bool {
    place["path"].is_string() || place["remote"].is_object()
}

/// Opens the file at `place` as text at a line and column.
pub fn open_file(host: &Host, place: &Value, (line, column): (u32, u32)) {
    let mut p = json!({"view":"text","line":line,"column":column});
    let key = if place["path"].is_string() {
        "path"
    } else {
        "remote"
    };
    p[key] = place[key].clone();
    host.notify("winc/openFile", p);
}

impl View {
    fn run(mut self, events: Receiver<(String, Value)>) -> Kept {
        self.link.render(json!([
            self.bar(false, false, false),
            {"type":"box","id":"note","children":[]},
            {"type":"box","id":"tree","grow":true,"children":[]},
            {"type":"box","id":"info","children":[]},
        ]));
        let mut stale = false;
        self.reload();
        self.scroll();
        let mut queue = VecDeque::new();
        loop {
            if queue.is_empty() {
                let wait = match (stale, &self.typed) {
                    (true, _) => SETTLE,
                    (_, Some(_)) => TYPING,
                    _ => Duration::MAX,
                };
                match events.recv_timeout(wait) {
                    Ok(event) => queue.push_back(event),
                    Err(RecvTimeoutError::Timeout) => {
                        if stale {
                            stale = false;
                            self.reload();
                        } else {
                            self.settle();
                            self.draw();
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        let secret = self.data.secret;
                        return Kept {
                            open: self.open,
                            selected: self.selected.filter(|_| !secret),
                            columns: self.columns,
                        };
                    }
                }
            }
            queue.extend(events.try_iter());
            let Some((method, p)) = queue.pop_front() else {
                continue;
            };
            if method.starts_with("winc/document") {
                stale = method != "winc/documentClosed";
                continue;
            }
            let more = queue.iter().any(|(next, _)| next == "winc/input");
            if method == "winc/input" && more {
                continue;
            }
            self.event(&method, &p);
            self.draw();
        }
    }

    /// Reads the document again and keeps the selection and the open containers.
    fn reload(&mut self) {
        let doc = {
            let docs = lock(&self.docs);
            docs.get(&self.document).map(|doc| Doc {
                name: doc.name.clone(),
                place: doc.place.clone(),
                language: doc.language.clone(),
                text: doc.text.clone(),
            })
        };
        let Some(doc) = doc else {
            return self.draw();
        };
        let lines = read::has_lines(&doc.name);
        self.data.name = doc.name;
        self.data.place = doc.place;
        self.data.secret = doc.language == "dotenv";
        self.note = None;
        self.problem = None;
        match read::read(&doc.text, &doc.language, lines) {
            Ok((root, repeated)) => {
                self.problem = repeated.map(|key| (explain(&self.link.host, &key), true));
                let first = self.data.root.is_none();
                self.data.root = Some(root);
                if first
                    && self.open.is_empty()
                    && let Some(root) = &self.data.root
                {
                    self.open = Open::first(root);
                }
                if first && !self.searching() {
                    self.selected.get_or_insert_default();
                }
                self.search();
                if first && !self.searching() {
                    self.uncover();
                }
            }
            Err(problem) if problem.key == "empty" => {
                self.data.root = None;
                self.open.clear();
                self.selected = None;
                self.problem = Some((self.link.host.tr("empty").to_owned(), false));
            }
            Err(problem) => {
                self.problem = Some((explain(&self.link.host, &problem), true));
            }
        }
        self.draw();
    }

    fn hits(&self, query: &str) -> Hits {
        let mut hits = Hits::default();
        let Some(root) = &self.data.root else {
            return hits;
        };
        let query = query.trim();
        hits.invalid = !query.is_empty()
            && !find(root, query, &mut |path, _| {
                hits.total += 1;
                if hits.paths.len() < MAX_ROWS {
                    hits.paths.push(path.clone());
                }
            });
        hits
    }

    fn search(&mut self) {
        self.hits = self.hits(&self.query);
        let Some(root) = &self.data.root else { return };
        if let Some(path) = &mut self.selected {
            while root.at_path(path).is_none() {
                path.pop();
            }
        }
    }

    fn show_hits(&mut self, query: String, hits: Hits) {
        self.note = None;
        self.query = query;
        self.hits = hits;
        self.shown = STEP;
        self.selected = (!self.searching()).then(Path::new);
        self.group = None;
    }

    /// Shows that the path that waits for a pause in typing finds nothing.
    fn settle(&mut self) {
        if let Some(query) = self.typed.take() {
            let hits = self.hits(&query);
            self.show_hits(query, hits);
        }
    }

    fn searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    fn select(&mut self, path: Path) {
        if self.selected.as_ref() != Some(&path) {
            self.group = None;
        }
        self.selected = Some(path);
    }

    /// Opens or closes a container of the tree.
    fn toggle(&mut self, path: &[Seg]) {
        if let Some(node) = self.data.root.as_ref().and_then(|root| root.at_path(path)) {
            self.open.toggle(path, node);
        }
    }

    /// Leaves the search and shows the selected value in the tree.
    fn reveal(&mut self) {
        self.clear();
        self.show();
    }

    /// Shows the row of the selected value.
    fn show(&mut self) {
        self.uncover();
        self.draw();
        if self.current().is_none() && !self.columns {
            self.open.clear();
            self.uncover();
            self.draw();
        }
        self.scroll();
    }

    /// Shows the values that `row` stands for. Returns the first of them, or the last.
    fn extend(&mut self, row: usize, last: bool) -> Option<Path> {
        let (path, before) = match self.rows.get(row)? {
            Row::Value(_) => return None,
            Row::More(path) => (path, false),
            Row::Before(path) => (path, true),
        };
        if self.searching() {
            self.shown += STEP;
            return self.hits.paths.get(self.shown - STEP).cloned();
        }
        let node = self.data.root.as_ref()?.at_path(path)?;
        let new = self.open.extend(path, node, before);
        let (seg, _) = node.child(if last { new.end - 1 } else { new.start })?;
        Some([path.as_slice(), &[seg]].concat())
    }

    /// Opens the containers around the selected value as far as its row needs.
    fn uncover(&mut self) {
        let (Some(root), Some(path)) = (&self.data.root, &self.selected) else {
            return;
        };
        self.open.uncover(root, path);
    }

    fn clear(&mut self) {
        self.query.clear();
        self.hits = Hits::default();
        self.selected.get_or_insert_default();
        self.link.host.notify(
            "winc/setInput",
            json!({"page":self.link.page,"tab":self.link.tab,"id":"find","value":""}),
        );
    }

    /// The row of the selected value.
    fn current(&self) -> Option<usize> {
        self.row_of(self.selected.as_ref()?)
    }

    fn row_of(&self, path: &[Seg]) -> Option<usize> {
        let same = |row: &Row| matches!(row, Row::Value(other) if other == path);
        self.rows.iter().position(same)
    }

    /// Scrolls to the row of the selected value.
    fn scroll(&self) {
        if let Some(i) = self.current() {
            self.scroll_to(i);
        }
    }

    fn scroll_to(&self, row: usize) {
        let (page, tab) = (&self.link.page, self.link.tab);
        let row = json!({"page":page,"tab":tab,"id":format!("r{row}")});
        self.link.host.request_then("winc/reveal", row, |_, _| {});
    }

    fn event(&mut self, method: &str, p: &Value) {
        let id = p["id"].as_str().unwrap_or_default();
        if matches!(method, "winc/click" | "winc/change" | "winc/key") {
            self.note = None;
            self.settle();
        }
        match (method, id) {
            ("winc/input", "find") => {
                let query = p["value"].as_str().unwrap_or_default();
                self.typed = None;
                if query != self.query {
                    let hits = self.hits(query);
                    if hits.total == 0 && is_path(query.trim()) {
                        self.typed = Some(query.to_owned());
                    } else {
                        self.show_hits(query.to_owned(), hits);
                    }
                }
            }
            ("winc/key", "find") => self.key(p["key"].as_str().unwrap_or_default()),
            ("winc/change", "view") => self.second = p["value"] == 1,
            ("winc/change", "sections") => self.section = p["value"].as_u64(),
            ("winc/change", "mode") => {
                self.columns = p["value"] == 1;
                if !self.searching() {
                    self.show();
                }
            }
            ("winc/change", "save") => {
                self.link.sent.remove("bar");
                if let Some(format) = p["value"].as_u64() {
                    self.save(format as usize);
                }
            }
            ("winc/pageResized", _) => self.width = pixels(&p["width"]),
            ("winc/click", "source") => self.source(),
            ("winc/click", "reveal") => self.reveal(),
            ("winc/click", "collapse") => {
                self.open.reset();
                self.select(Path::new());
            }
            ("winc/click", _) => self.click(id),
            _ => {}
        }
    }

    fn key(&mut self, key: &str) {
        match key {
            "escape" if self.searching() => self.reveal(),
            "enter" if self.searching() => {
                if self.selected.is_none() {
                    self.key("down");
                }
                if self.selected.is_some() {
                    self.reveal();
                }
            }
            "escape" if self.columns => {
                if let Some(path) = &mut self.selected {
                    path.pop();
                }
                self.show();
            }
            "enter" if self.columns => {
                let path = self.selected.as_deref().unwrap_or_default();
                let node = self.data.root.as_ref().and_then(|root| root.at_path(path));
                if let Some((seg, _)) = node.and_then(|node| node.child(0)) {
                    self.select([path, &[seg]].concat());
                    self.show();
                }
            }
            "enter" => {
                if let Some(path) = self.selected.clone() {
                    self.toggle(&path);
                }
            }
            "up" if self.searching() && self.current().is_none_or(|row| row == 0) => {
                self.selected = None;
            }
            "up" | "down" => {
                let next = match (self.current(), key) {
                    (None, _) => 0,
                    (Some(i), "up") => i.saturating_sub(1),
                    (Some(i), _) => i + 1,
                };
                let path = match self.rows.get(next) {
                    Some(Row::Value(path)) => Some(path.clone()),
                    Some(Row::More(path) | Row::Before(path))
                        if self.columns
                            && !self.searching()
                            && !self.beside_selected(&[path, &[Seg::Index(0)][..]].concat()) =>
                    {
                        None
                    }
                    _ => self.extend(next, key == "up"),
                };
                if let Some(path) = path
                    && (!self.columns || self.searching() || self.beside_selected(&path))
                {
                    self.select(path);
                    if self.searching() {
                        self.draw();
                        self.scroll();
                    } else {
                        self.show();
                    }
                }
            }
            _ => {}
        }
    }

    /// Whether `path` is in the column of the selected value.
    fn beside_selected(&self, path: &[Seg]) -> bool {
        let above = |path: &[Seg]| path[..path.len().saturating_sub(1)].to_vec();
        self.selected
            .as_ref()
            .is_none_or(|selected| above(selected) == above(path))
    }

    /// A click on a row (`r1`), its arrow (`a1`) or icon (`i1`), a step of the path (`p1`), a group of values (`g1`) or a
    /// place in the open group (`v1`).
    fn click(&mut self, id: &str) {
        let Some((kind, Ok(i))) = id.split_at_checked(1).map(|(k, n)| (k, n.parse::<usize>()))
        else {
            return;
        };
        let kind = if matches!(kind, "a" | "i") { "r" } else { kind };
        if kind == "r" {
            let find = json!({"page":self.link.page,"tab":self.link.tab,"id":"find"});
            self.link.host.request_then("winc/focus", find, |_, _| {});
        }
        match kind {
            "r" => match self.rows.get(i) {
                Some(Row::Value(path)) => {
                    let path = path.clone();
                    if !self.searching() && !self.columns {
                        self.toggle(&path);
                    }
                    self.select(path);
                }
                Some(row) => {
                    let before = matches!(row, Row::Before(_));
                    let next = self.extend(i, before);
                    self.draw();
                    if let Some(row) = next.and_then(|path| self.row_of(&path)) {
                        self.scroll_to(row);
                    }
                }
                None => {}
            },
            "p" => {
                let mut path = self.selected.clone().unwrap_or_default();
                path.truncate(i);
                self.select(path);
                if !self.searching() {
                    self.draw();
                    self.scroll();
                }
            }
            "g" => self.group = (self.group != Some(i)).then_some(i),
            "v" => {
                let place = self.group.and_then(|group| {
                    let groups = self.groups();
                    groups.get(group)?.places.get(i).cloned()
                });
                if let Some(path) = place {
                    self.selected = Some(path);
                    self.reveal();
                }
            }
            _ => {}
        }
    }

    fn draw(&mut self) {
        let host = self.link.host.clone();
        self.rows.clear();
        let (mut note, mut rows) = (Vec::new(), Vec::new());
        match self.note.as_ref().or(self.problem.as_ref()) {
            Some((text, true)) => note.push(json!({"type":"text","tone":"warning","text":text})),
            Some((text, false)) if self.data.root.is_none() => rows.push(muted(text.as_str())),
            Some((text, false)) => note.push(muted(text.as_str())),
            None => {}
        }
        let mut info = Vec::new();
        let (mut placed, mut whole) = (false, false);
        if let Some(root) = self.data.root.take() {
            if self.searching() {
                self.results(&root, &mut rows);
            } else if self.columns && root.len() > 0 {
                self.finder(&root, &mut rows);
            } else {
                let depth = self.open.depth(&root, &mut Path::new());
                let grid = Grid::new(self.width, depth);
                self.walk(&root, &mut Path::new(), &mut Vec::new(), grid, &mut rows);
            }
            if self.rows.len() >= MAX_ROWS {
                rows.push(muted(host.tr("rows")));
            }
            info = self.info(&root);
            let node = self.selected.as_ref().map(|path| root.at_path(path));
            placed = matches!(node, Some(Some(node)) if node.at.0 > 0);
            whole = match node {
                Some(node) => node.is_some_and(Node::is_container),
                None => self.hits.total > 0,
            };
            self.data.root = Some(root);
        }
        let flat = self.data.root.as_ref().is_none_or(|root| root.len() == 0);
        let collapse = !(flat || self.columns || self.searching());
        let bar = self.bar(collapse, placed, whole);
        self.link.update("bar", bar);
        let group = |id: &str, gap: u64, children: Vec<Value>| json!({"type":"box","id":id,"gap":gap,"children":children});
        self.link.update("note", group("note", 8, note));
        let mut tree = group("tree", 0, rows);
        tree["grow"] = json!(true);
        if self.rows.is_empty() {
            tree["align"] = json!("center");
        }
        self.link.update("tree", tree);
        let shown = !info.is_empty();
        let mut details = group("info", 10, info);
        if shown {
            details["style"] = json!("card");
            details["maxHeight"] = json!(INFO_HEIGHT);
        }
        self.link.update("info", details);
    }

    /// The toolbar. `collapse`, `source` and `save` tell whether their controls are enabled.
    fn bar(&self, collapse: bool, source: bool, save: bool) -> Value {
        let host = &self.link.host;
        let find = json!({"type":"box","gap":2,"children":[
            {"type":"box","children":[]},
            {"type":"input","id":"find","placeholder":host.tr("find"),
             "tooltip":host.tr("find.tip"),"keys":["up","down","enter","escape"]},
        ]});
        let mut mode = json!({"type":"select","id":"mode","value":usize::from(self.columns),
            "options":[host.tr("mode.tree"),host.tr("mode.columns")]});
        match self.width < VIEW_BUTTONS {
            true => mode["compact"] = json!(true),
            false => mode["kind"] = json!("buttons"),
        }
        let mut all = button(host, "collapse", "winc:layers");
        all["disabled"] = json!(!collapse);
        let mut place = button(host, "source", "winc:file-code");
        place["disabled"] = json!(!(source && is_file(&self.data.place)));
        let save = self.formats(save);
        let row =
            |children: Value| json!({"type":"box","direction":"row","gap":8,"children":children});
        let mut bar = match self.width < ONE_LINE {
            true => json!({"type":"box","gap":8,"children":[
                find, row(json!([row(json!([mode, all])), place, save])),
            ]}),
            false => row(json!([find, mode, all, place, save])),
        };
        bar["id"] = json!("bar");
        bar
    }

    /// Adds a row for `path` that shows `spans`.
    fn row(&mut self, row: Row, mut spans: Vec<Value>, rows: &mut Vec<Value>) {
        let columns = self.columns && !self.searching();
        let selected = self.selected.as_ref().is_some_and(|selected| match &row {
            Row::Value(path) if columns => selected.starts_with(path),
            Row::Value(path) => selected == path,
            Row::More(_) | Row::Before(_) => false,
        });
        if selected {
            for span in &mut spans {
                span["dim"] = json!(false);
            }
        }
        rows.push(
            json!({"type":"box","id":format!("r{}", self.rows.len()),"click":true,"gap":0,
            "selected":selected,"children":[{"type":"text","mono":true,"spans":spans}]}),
        );
        self.rows.push(row);
    }

    /// The value `node` at `path` as its row shows it.
    fn cell(&self, node: &Node, path: &[Seg], max: usize) -> Vec<Value> {
        let hidden = matches!(&node.kind, Kind::Text(text) if !text.is_empty())
            && self.data.secret
            && self.selected.as_deref() != Some(path);
        match hidden {
            true => vec![json!({"text":HIDDEN,"dim":true})],
            false => {
                let mut spans = cell(node, max);
                if self.data.secret && node.is_container() {
                    spans.truncate(1);
                }
                spans
            }
        }
    }

    /// Adds the rows of `node`, which is at `path`. `lines` holds for each level above whether
    /// more rows of it follow.
    fn walk(
        &mut self,
        node: &Node,
        path: &mut Path,
        lines: &mut Vec<bool>,
        grid: Grid,
        rows: &mut Vec<Value>,
    ) {
        if self.rows.len() >= MAX_ROWS {
            return;
        }
        let row = self.rows.len();
        let shown = self.open.shown(path, node);
        let open = (node.len() > 0).then_some(shown.is_some());
        let left = grid.columns(lines.len());
        let value: Vec<Value> = match node.len() {
            0 => self.cell(node, path, VALUE),
            _ => cell(node, 0).into_iter().take(1).collect(),
        };
        let texts = value.iter().filter_map(|span| span["text"].as_str());
        let least = texts.map(columns).sum::<usize>() + 2;
        let max = left.saturating_sub(least.min(left / 2)).clamp(1, MAX_CELL);
        let name = match path.last() {
            Some(Seg::Key(key)) => named(key, max),
            Some(Seg::Index(i)) => i.to_string(),
            None => clip(&self.data.name, max),
        };
        let left = left.saturating_sub(columns(&name) + 2);
        let mut spans = vec![match path.last() {
            Some(Seg::Index(_)) => json!({"text":name,"dim":true}),
            _ => json!({"text":name,"bold":node.is_container()}),
        }];
        spans.push(json!({"text":"  "}));
        if node.len() > 0 {
            let left = left.saturating_sub(least);
            spans.extend(value);
            if shown.is_none() && !self.data.secret && left >= VALUE {
                let text = format!("  {}", peek(node, left.min(MAX_PEEK)));
                spans.push(json!({"text":text,"dim":true}));
            }
        } else {
            spans.extend(self.cell(node, path, left.clamp(1, MAX_CELL)));
        }
        self.row(Row::Value(path.clone()), spans, rows);
        beside(grid, row, Some(node), open, lines, rows);
        let Some(shown) = shown else { return };
        let left = node.len() - shown.end;
        lines.push(true);
        if self.rest(Row::Before(path.clone()), shown.start, rows) {
            beside(grid, self.rows.len() - 1, None, None, lines, rows);
        }
        for i in shown.clone() {
            let Some((seg, child)) = node.child(i) else {
                break;
            };
            lines.pop();
            lines.push(i + 1 < shown.end || left > 0);
            path.push(seg);
            self.walk(child, path, lines, grid, rows);
            path.pop();
        }
        lines.pop();
        lines.push(false);
        if self.rows.len() < MAX_ROWS && self.rest(Row::More(path.clone()), left, rows) {
            beside(grid, self.rows.len() - 1, None, None, lines, rows);
        }
        lines.pop();
    }

    /// Adds `row` for the `n` values that are not shown. Returns whether there are any.
    fn rest(&mut self, row: Row, n: usize, rows: &mut Vec<Value>) -> bool {
        if n > 0 {
            let key = match row {
                Row::Before(_) => "before",
                _ => "more",
            };
            let messages = self.link.host.messages();
            let text = messages.format(key, &[("n", &n.to_string())]);
            let spans = vec![json!({"text":text,"dim":true,"italic":true})];
            self.row(row, spans, rows);
        }
        n > 0
    }

    /// Adds a column for each of the last containers on the way to the selected value.
    fn finder(&mut self, root: &Node, rows: &mut Vec<Value>) {
        let selected = self.selected.clone().unwrap_or_default();
        let levels: Vec<(&[Seg], &Node)> = (0..=selected.len())
            .map(|depth| &selected[..depth])
            .filter_map(|path| Some((path, root.at_path(path)?)))
            .filter(|(_, node)| node.len() > 0)
            .collect();
        let mut columns = Vec::new();
        for (path, node) in levels.iter().skip(levels.len().saturating_sub(COLUMNS)) {
            let mut column = Vec::new();
            let shown = self.open.shown(path, node);
            let shown = shown.unwrap_or(0..node.len().min(STEP));
            self.rest(Row::Before(path.to_vec()), shown.start, &mut column);
            for (seg, child) in shown.clone().filter_map(|i| node.child(i)) {
                let (name, dim) = match &seg {
                    Seg::Key(key) => (named(key, NARROW - 8), false),
                    Seg::Index(i) => (i.to_string(), true),
                };
                let used = name.chars().map(width).sum::<usize>() + 4;
                let bold = !dim && child.is_container();
                let mut spans = vec![
                    json!({"text":name,"dim":dim,"bold":bold}),
                    json!({"text":"  "}),
                ];
                let path = [*path, &[seg]].concat();
                spans.extend(self.cell(child, &path, NARROW.saturating_sub(used).max(4)));
                self.row(Row::Value(path), spans, &mut column);
            }
            let left = node.len() - shown.end;
            self.rest(Row::More(path.to_vec()), left, &mut column);
            let title = match path.last() {
                Some(Seg::Key(key)) => named(key, NARROW),
                Some(Seg::Index(i)) => format!("[{i}]"),
                None => clip(&self.data.name, NARROW),
            };
            columns.push(json!({"type":"box","gap":6,"children":[
                {"type":"text","mono":true,"spans":[{"text":format!("\u{a0}{title}"),"dim":true}]},
                {"type":"separator"},
                {"type":"box","id":format!("c{}", path.len()),"gap":0,
                 "maxHeight":COLUMN_HEIGHT,"children":column},
            ]}));
        }
        columns.resize(COLUMNS, json!({"type":"box","children":[]}));
        rows.push(json!({"type":"box","direction":"row","gap":12,"children":columns}));
    }

    fn results(&mut self, root: &Node, rows: &mut Vec<Value>) {
        let host = self.link.host.clone();
        if self.hits.invalid || self.hits.total == 0 {
            let key = if self.hits.invalid { "invalid" } else { "none" };
            return rows.push(muted(host.tr(key)));
        }
        let query = self.query.trim();
        let pattern = pattern(query).filter(|_| !is_path(query));
        let paths: Vec<Path> = self.hits.paths.iter().take(self.shown).cloned().collect();
        for path in paths {
            let Some(node) = root.at_path(&path) else {
                continue;
            };
            let mut spans = marked(&clip(&show(&path), MAX_PATH), pattern.as_ref());
            spans.push(json!({"text":"  "}));
            spans.extend(self.cell(node, &path, MAX_CELL));
            self.row(Row::Value(path), spans, rows);
        }
        if self.hits.paths.len() > self.shown {
            let left = self.hits.total - self.shown;
            self.rest(Row::More(Path::new()), left, rows);
        }
    }

    /// The details of the selected value or of the search results.
    fn info(&self, root: &Node) -> Vec<Value> {
        let host = &self.link.host;
        let messages = host.messages();
        let mut nodes = Vec::new();
        let count = |key: &str, n: usize| messages.format(key, &[("n", &n.to_string())]);
        let Some(path) = &self.selected else {
            if self.hits.total == 0 {
                return nodes;
            }
            nodes.push(muted(count("matches", self.hits.total)));
            let open = self.section.filter(|section| *section == 0);
            let mut values = json!({"type":"box","children":[]});
            if open.is_some() {
                let found = self.hits.paths.iter().filter_map(|path| root.at_path(path));
                values = match copied(found, MAX_COPIED) {
                    Some(list) if list.len() == self.hits.total => {
                        code(&write::json(&list, true, MAX_JSON), "json")
                    }
                    _ => muted(host.tr("large")),
                };
            }
            nodes.push(json!({"type":"tabs","kind":"accordion","id":"sections",
                "titles":[host.tr("value")],"selected":open,"children":[values]}));
            return nodes;
        };
        let Some(node) = root.at_path(path) else {
            return nodes;
        };
        let hint = infer::hint(node);
        let kind = match &node.kind {
            Kind::Null => "null".to_owned(),
            Kind::Bool(_) => host.tr("type.bool").to_owned(),
            Kind::Number(_) => host.tr("type.number").to_owned(),
            Kind::Text(text) => count("type.text", text.chars().count()),
            Kind::List(items) => count("type.list", items.len()),
            Kind::Map(members) => count("type.map", members.len()),
        };
        let kind = match &hint {
            Some(hint) => format!("{kind} · {}", host.tr(name(hint))),
            None => kind,
        };
        let mut head = crumbs(path);
        head.push(json!({"text":format!("\u{a0}\u{a0}\u{a0}{kind}"),"dim":true}));
        let head = json!({"type":"text","mono":true,"spans":head});
        nodes.push(match self.searching() {
            true => json!({"type":"box","direction":"row","gap":8,
                "children":[head, button(host, "reveal", "winc:list")]}),
            false => head,
        });
        if let Some(hint) = &hint {
            nodes.extend(describe(host, hint));
        }
        if node.is_container() {
            let mut sections = [(); 2].map(|()| json!({"type":"box","children":[]}));
            match self.section {
                Some(0) => {
                    sections[0] = code(&write::json(node, true, MAX_JSON), "json");
                }
                Some(1) => {
                    let schema = write::json(&write::schema(node), true, MAX_JSON);
                    sections[1] = code(&schema, "json");
                }
                _ => {}
            }
            nodes.push(json!({"type":"tabs","kind":"accordion","id":"sections",
                "titles":[host.tr("value"),host.tr("schema")],
                "selected":self.section,"children":sections}));
        } else if repeats(path) {
            let empty = json!({"type":"box","children":[]});
            let children = match self.second {
                true => [empty, self.related(root, path)],
                false => [code(&write::plain(node), ""), empty],
            };
            nodes.push(json!({"type":"tabs","id":"view",
                "titles":[host.tr("value"),host.tr("related")],
                "selected":usize::from(self.second),"children":children}));
        } else if !matches!(node.kind, Kind::Null) {
            nodes.push(code(&write::plain(node), ""));
        }
        nodes
    }

    /// The menu that saves the selected container or the search results, or a disabled one.
    fn formats(&self, enabled: bool) -> Value {
        let host = &self.link.host;
        let tip = match is_file(&self.data.place) {
            true => "save.tip",
            false => "unsaved",
        };
        json!({"type":"select","compact":true,"id":"save","icon":"winc:save",
            "tooltip":host.tr(tip),"disabled":!(enabled && is_file(&self.data.place)),
            "options":FORMATS,"value":null})
    }

    /// The values at the selected path in every item, the most frequent first.
    fn groups(&self) -> Vec<Group> {
        match (&self.data.root, &self.selected) {
            (Some(root), Some(path)) => groups(root, path),
            _ => Vec::new(),
        }
    }

    fn related(&self, root: &Node, path: &[Seg]) -> Value {
        let groups = groups(root, path);
        let mut rows = Vec::new();
        let width = groups.first().map_or(1, |g| g.count.to_string().len());
        for (i, group) in groups.iter().take(MAX_GROUPS).enumerate() {
            let count = format!("{:\u{a0}>width$}×  ", group.count);
            let mut spans = vec![json!({"text":count,"dim":true})];
            match &group.value {
                Some(node) => spans.extend(cell(node, MAX_CELL)),
                None => spans.push(
                    json!({"text":self.link.host.tr("missing"),"fg":"ansi:yellow","italic":true}),
                ),
            }
            rows.push(
                json!({"type":"box","id":format!("g{i}"),"click":group.value.is_some(),"gap":0,
                "selected":self.group == Some(i),
                "children":[{"type":"text","mono":true,"spans":spans}]}),
            );
            if self.group == Some(i) && group.value.is_some() {
                for (j, place) in group.places.iter().enumerate() {
                    let pad = "\u{a0}".repeat(width + 3);
                    rows.push(json!({"type":"text","mono":true,
                        "spans":[pad, {"text":show(place),"link":format!("v{j}")}]}));
                }
            }
        }
        if groups.len() > MAX_GROUPS {
            let left = (groups.len() - MAX_GROUPS).to_string();
            rows.push(muted(
                self.link.host.messages().format("groups", &[("n", &left)]),
            ));
        }
        json!({"type":"box","gap":0,"children":rows})
    }

    /// Opens the selected value in the source.
    fn source(&mut self) {
        let root = self.data.root.as_ref();
        let node = self.selected.as_ref().and_then(|path| root?.at_path(path));
        if let Some(node) = node {
            open_file(&self.link.host, &self.data.place, node.at);
        }
    }

    /// Writes the selected value or the search results to a new file and opens it.
    fn save(&mut self, format: usize) {
        let host = &self.link.host;
        let Some(root) = &self.data.root else { return };
        let list;
        let mut paths = Vec::new();
        let node = match &self.selected {
            Some(path) => root.at_path(path),
            None => {
                let mut nodes = Vec::new();
                find(root, self.query.trim(), &mut |path, node| {
                    paths.push(path.clone());
                    nodes.push(node);
                });
                list = copied(nodes.into_iter(), MAX_COPIED * 100);
                list.as_ref()
            }
        };
        let Some(node) = node else {
            self.note = Some((host.tr("large").to_owned(), true));
            return;
        };
        let (text, extension) = match format {
            0 => (write::json_file(node), "json"),
            1 => (Ok(write::yaml(node)), "yaml"),
            2 => (write::toml(node), "toml"),
            _ => (write::csv(node), "csv"),
        };
        let start = Instant::now();
        let written = match text {
            Ok(text) if text.len() > MAX_FILE => Err(host.tr("size").to_owned()),
            Ok(text) => self.write(&text, extension),
            Err(Unfit { key, path }) => {
                let (base, rest) = match (&self.selected, path.split_first()) {
                    (None, Some((Seg::Index(i), rest))) => (&paths[*i], rest),
                    (base, _) => (base.as_ref().unwrap_or(&path), &path[..]),
                };
                let path = show(&[base, rest].concat());
                Err(host.messages().format(key, &[("path", &path)]))
            }
        };
        match written {
            Ok(place) if start.elapsed() > OPEN_TIME => {
                let path = place["path"].as_str().or(place["remote"]["path"].as_str());
                let name = path.unwrap_or_default().rsplit(['/', '\\']).next();
                let args = [("name", name.unwrap_or_default())];
                self.note = Some((host.messages().format("saved", &args), false));
            }
            Ok(place) => open_file(host, &place, (1, 1)),
            Err(reason) => self.note = Some((reason, true)),
        }
    }

    /// Writes `text` beside the document under a name that is not taken.
    fn write(&self, text: &str, extension: &str) -> Result<Value, String> {
        let stem = match self.data.name.rsplit_once('.') {
            Some((stem, _)) if !stem.is_empty() => stem,
            _ => self.data.name.trim_start_matches('.'),
        };
        for n in 0..100 {
            let name = match n {
                0 => format!("{stem}.{extension}"),
                n => format!("{stem}-{n}.{extension}"),
            };
            let place = self.beside(&name);
            if !self.exists(&place)? {
                self.send(&place, text.as_bytes())?;
                return Ok(place);
            }
        }
        Err(self.link.host.tr("taken").to_owned())
    }

    /// The place of a file `name` in the folder of the document.
    fn beside(&self, name: &str) -> Value {
        let sibling = |path: &Value| {
            let path = path.as_str().unwrap_or_default();
            let folder = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
            format!("{}{name}", &path[..folder])
        };
        let place = &self.data.place;
        if place["path"].is_string() {
            return json!({"path":sibling(&place["path"])});
        }
        let remote = &place["remote"];
        json!({"remote":{"host":remote["host"],"path":sibling(&remote["path"])}})
    }

    /// Whether there is something at `place`, or why this cannot be told.
    fn exists(&self, place: &Value) -> Result<bool, String> {
        if let Some(path) = place["path"].as_str() {
            return Ok(std::fs::symlink_metadata(path).is_ok());
        }
        let start = Instant::now();
        let mut p = place.clone();
        p["offset"] = json!(0);
        p["length"] = json!(1);
        let reply = (self.link.host).request("winc/readFile", p, FILE_TIMEOUT, &Default::default());
        match reply {
            Err(e) if e.code() == -32007 && start.elapsed() < FILE_TIMEOUT / 2 => Ok(false),
            Err(e) if !matches!(e.code(), -32001 | -32010) => Err(self.unwritten(&e)),
            _ => Ok(true),
        }
    }

    fn unwritten(&self, error: &RpcError) -> String {
        let messages = self.link.host.messages();
        let reason = error.to_value(messages)["message"].take();
        let reason = reason.as_str().unwrap_or_default();
        messages.format("unwritten", &[("reason", reason)])
    }

    fn send(&self, place: &Value, bytes: &[u8]) -> Result<(), String> {
        let host = &self.link.host;
        let mut offset = 0;
        loop {
            let end = bytes.len().min(offset + CHUNK);
            let mut p = place.clone();
            p["base64"] = json!(BASE64_STANDARD.encode(&bytes[offset..end]));
            p["offset"] = json!(offset);
            p["length"] = json!(bytes.len());
            host.request("winc/writeFile", p, FILE_TIMEOUT, &Default::default())
                .map_err(|e| self.unwritten(&e))?;
            offset = end;
            if offset == bytes.len() {
                return Ok(());
            }
        }
    }
}

/// Equal values of one field.
struct Group {
    /// `None` for the places without the field.
    value: Option<Node>,
    count: usize,
    places: Vec<Path>,
}

fn groups(root: &Node, path: &[Seg]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut index = HashMap::new();
    related(root, path, &mut Path::new(), &mut |place, node| {
        let key = node.map(|node| write::json(node, false, MAX_GROUP_KEY));
        let i = *index.entry(key).or_insert_with(|| {
            groups.push(Group {
                value: node.cloned(),
                count: 0,
                places: Vec::new(),
            });
            groups.len() - 1
        });
        groups[i].count += 1;
        if groups[i].places.len() < MAX_PLACES {
            groups[i].places.push(place.clone());
        }
    });
    groups.sort_by_key(|group| std::cmp::Reverse(group.count));
    groups
}

/// `text` with the parts that match `pattern` in bold.
fn marked(text: &str, pattern: Option<&Regex>) -> Vec<Value> {
    let mut spans = Vec::new();
    let mut from = 0;
    for found in pattern.into_iter().flat_map(|p| p.find_iter(text)) {
        spans.push(json!({"text":text[from..found.start()]}));
        spans.push(json!({"text":found.as_str(),"bold":true}));
        from = found.end();
    }
    spans.push(json!({"text":text[from..]}));
    spans
}

/// `path` in JSONPath syntax. Each step is a link that selects it.
fn crumbs(path: &[Seg]) -> Vec<Value> {
    let mut spans = vec![match path {
        [] => json!({"text":"$","bold":true}),
        _ => json!({"text":"$","link":"p0"}),
    }];
    for (i, seg) in path.iter().enumerate() {
        let step = show(std::slice::from_ref(seg));
        spans.push(json!({"text":step[1..2],"dim":true}));
        let text = clip(&step[2..], MAX_CELL);
        let mut span = json!({"text":text,"bold":true});
        if i + 1 < path.len() {
            span = json!({"text":text,"link":format!("p{}", i + 1)});
        }
        spans.push(span);
    }
    spans
}

/// The locale key of the name of `hint`.
fn name(hint: &Hint) -> &'static str {
    match hint {
        Hint::Time(_) => "hint.time",
        Hint::Date => "hint.date",
        Hint::Unix(_) => "hint.unix",
        Hint::Url(_) => "hint.url",
        Hint::Color(_) => "hint.color",
        Hint::Image { .. } => "hint.image",
        Hint::Token { .. } => "hint.token",
        Hint::Json(_) => "hint.json",
        Hint::Email => "hint.email",
        Hint::Uuid(_) => "hint.uuid",
        Hint::Address => "hint.address",
    }
}

/// Lines of a label and a text.
fn facts(facts: &[(&str, String)]) -> Value {
    let mut spans = Vec::new();
    let widest = facts.iter().map(|(label, _)| columns(label)).max();
    for (i, (label, text)) in facts.iter().enumerate() {
        let start = if i > 0 { "\n" } else { "" };
        let pad = "\u{a0}".repeat(widest.unwrap_or(0) - columns(label) + 2);
        spans.push(json!({"text":format!("{start}{label}{pad}"),"dim":true}));
        spans.push(json!({"text":clip(text, 500)}));
    }
    json!({"type":"text","mono":true,"spans":spans})
}

fn times(host: &Host, time: Timestamp) -> Value {
    let show = |zone| {
        let zoned = time.to_zoned(zone);
        zoned.strftime("%Y-%m-%d %H:%M:%S %:z").to_string()
    };
    let local = show(TimeZone::system());
    let width = local.chars().count();
    let utc = format!("{:\u{a0}<width$}", show(TimeZone::UTC));
    let unix = format!("{:\u{a0}<width$}", time.as_second());
    json!({"type":"text","mono":true,"spans":[
        local, {"text":format!("  {}\n", host.tr("time.local")),"dim":true},
        utc, {"text":"  UTC\n","dim":true},
        unix, {"text":"  Unix","dim":true},
    ]})
}

fn describe(host: &Host, hint: &Hint) -> Vec<Value> {
    match hint {
        Hint::Time(time) | Hint::Unix(time) => vec![times(host, *time)],
        Hint::Url(url) => {
            let mut lines = vec![
                (
                    host.tr("url.host"),
                    url.host_str().unwrap_or_default().to_owned(),
                ),
                (host.tr("url.path"), url.path().to_owned()),
            ];
            for (key, value) in url.query_pairs().take(20) {
                lines.push((host.tr("url.query"), format!("{key} = {value}")));
            }
            let mut nodes = vec![facts(&lines)];
            if url.as_str().chars().count() <= 2048 {
                nodes.push(json!({"type":"link","text":host.tr("url.open"),"url":url.as_str()}));
            }
            nodes
        }
        Hint::Color(color) => {
            let swatch = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 120 32\"><rect x=\".5\" \
                 y=\".5\" width=\"119\" height=\"31\" rx=\"6\" fill=\"{color}\" \
                 stroke=\"currentColor\" stroke-opacity=\".25\"/></svg>"
            );
            vec![json!({"type":"svg","source":swatch,"width":120,"height":32,"alt":color})]
        }
        Hint::Image { mime, data } => {
            vec![json!({"type":"image","mime":mime,"data":data,"height":160,
                "alt":host.tr("image.broken")})]
        }
        Hint::Token { header, payload } => {
            let mut nodes = Vec::new();
            for claim in ["iat", "nbf", "exp"] {
                if let Some(node) = payload.member(claim)
                    && let Some(Hint::Unix(time)) = infer::hint(node)
                {
                    let zoned = time.to_zoned(TimeZone::system());
                    let text = zoned.strftime("%Y-%m-%d %H:%M:%S %:z").to_string();
                    nodes.push((claim, text));
                }
            }
            let mut out = Vec::new();
            if !nodes.is_empty() {
                out.push(facts(&nodes));
            }
            out.push(code(&write::json(header, true, MAX_JSON), "json"));
            out.push(code(&write::json(payload, true, MAX_JSON), "json"));
            out
        }
        Hint::Json(node) => vec![code(&write::json(node, true, MAX_JSON), "json")],
        Hint::Uuid(version) => vec![facts(&[(host.tr("uuid.version"), version.to_string())])],
        Hint::Date | Hint::Email | Hint::Address => Vec::new(),
    }
}
