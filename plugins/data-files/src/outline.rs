//! The outline of the document in the editor, a section below the file tree.

use crate::branch::Grid;
use crate::open::{Open, STEP};
use crate::page::{
    Link, MAX_ROWS, Row, clip, explain, is_file, muted, named, open_file, pixels, title,
};
use crate::read::{self, LANGUAGES};
use crate::value::{Kind, Node, Path, Seg};
use crate::write;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How long a document must be left alone before it is read again.
const SETTLE: Duration = Duration::from_millis(300);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Logical pixels that a monospaced character takes, and those beside the name of a row.
const CHARACTER: usize = 7;
const MARGIN: usize = 12;
/// Characters of a name in the narrowest section.
const MIN_COLUMNS: usize = 12;

/// The document in the editor.
struct Current {
    id: u64,
    language: String,
    /// `path` and `remote`, as Winc names the file.
    place: Value,
    /// The revision that was read last, and the last one after it.
    read: Option<u64>,
    changed: u64,
}

pub struct Outline {
    link: Link,
    /// Logical pixels of the page.
    width: usize,
    doc: Option<Current>,
    root: Option<Node>,
    /// What the page says without rows.
    message: String,
    open: Open,
    /// The open containers of the documents that were shown before.
    kept: HashMap<u64, Open>,
    /// A document and the line and column of the caret in it.
    caret: (u64, (u32, u32)),
    /// The value that was clicked last, and where it starts.
    target: Option<(Path, (u32, u32))>,
    rows: Vec<Row>,
    nodes: Vec<Value>,
    /// The row of the value at the caret.
    marked: Option<usize>,
    /// When the document is read.
    due: Option<Instant>,
}

/// The place of the caret in a list of selections.
fn caret(selections: &Value) -> (u32, u32) {
    let main = &selections[0];
    let end = if main["reversed"] == true {
        "start"
    } else {
        "end"
    };
    let number = |key: &str| main[end][key].as_u64().unwrap_or(1) as u32;
    (number("line"), number("column"))
}

/// A value by the numbers of the children on the way to it, and where it starts.
type Found = (Vec<usize>, (u32, u32));

/// Looks for the last value that starts at or before `caret`, where a value inside of another
/// wins a tie, and for the first one that starts after it on the same line.
fn visit(
    node: &Node,
    way: &mut Vec<usize>,
    caret: (u32, u32),
    before: &mut Found,
    after: &mut Option<Found>,
) {
    if node.at.0 > 0 && node.at <= caret {
        if node.at > before.1 || (node.at == before.1 && way.starts_with(&before.0)) {
            before.0.clone_from(way);
            before.1 = node.at;
        }
    } else if node.at.0 == caret.0 && after.as_ref().is_none_or(|(_, at)| node.at < *at) {
        *after = Some((way.clone(), node.at));
    }
    let mut child = |(i, child)| {
        way.push(i);
        visit(child, way, caret, before, after);
        way.pop();
    };
    match &node.kind {
        Kind::List(items) => items.iter().enumerate().for_each(child),
        Kind::Map(members) => {
            for (i, (_, member)) in members.iter().enumerate() {
                child((i, member));
            }
        }
        _ => {}
    }
}

/// The path of the value at `caret`.
fn locate(root: &Node, caret: (u32, u32)) -> Path {
    let (mut before, mut after) = ((Vec::new(), (0, 0)), None);
    visit(root, &mut Vec::new(), caret, &mut before, &mut after);
    let way = match after {
        Some((way, _)) if before.1.0 < caret.0 => way,
        _ => before.0,
    };
    let mut node = root;
    let mut path = Path::new();
    for i in way {
        let Some((seg, child)) = node.child(i) else {
            break;
        };
        path.push(seg);
        node = child;
    }
    path
}

impl Outline {
    pub fn new(link: Link, width: &Value) -> Self {
        Self {
            link,
            width: pixels(width),
            doc: None,
            root: None,
            message: String::new(),
            open: Open::default(),
            kept: HashMap::new(),
            caret: (0, (1, 1)),
            target: None,
            rows: Vec::new(),
            nodes: Vec::new(),
            marked: None,
            due: None,
        }
    }

    /// Shows the document that `editor` describes and handles `events` until the page closes.
    pub fn run(mut self, editor: &Value, events: Receiver<(String, Value)>) {
        let watch = json!({"enabled":true});
        self.link.host.notify("winc/watchSelection", watch);
        self.switch(editor);
        let mut next = None;
        loop {
            let wait = self.due.map_or(Duration::MAX, |due| {
                due.saturating_duration_since(Instant::now())
            });
            let (method, p) = match next.take().map_or_else(|| events.recv_timeout(wait), Ok) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => {
                    self.due = None;
                    self.read();
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if method == "winc/selectionChanged"
                && let Ok(later) = events.try_recv()
            {
                let replaced = later.0 == method;
                next = Some(later);
                if replaced {
                    continue;
                }
            }
            match &*method {
                "winc/activeEditorChanged" => self.switch(&p),
                "winc/selectionChanged" => self.follow(&p),
                "winc/pageResized" => {
                    let width = pixels(&p["width"]);
                    if width != self.width {
                        self.width = width;
                        self.draw();
                    }
                }
                "winc/click" => self.click(p["id"].as_str().unwrap_or_default()),
                _ => {}
            }
        }
    }

    /// Takes the current tab of the editor. The preview of a document counts as the document.
    fn switch(&mut self, editor: &Value) {
        let shown = match editor["document"].is_u64() {
            true => editor,
            false => &editor["preview"],
        };
        let language = shown["language"].as_str().unwrap_or_default();
        let id = shown["document"].as_u64();
        let id = id.filter(|_| LANGUAGES.contains(&language));
        if let (Some(doc), Some(id)) = (&mut self.doc, id)
            && doc.id == id
            && doc.language == language
        {
            if editor["document"].is_u64() {
                doc.place = json!({"path":editor["path"],"remote":editor["remote"]});
            }
            return;
        }
        if let Some(doc) = self.doc.take() {
            self.kept.insert(doc.id, std::mem::take(&mut self.open));
        }
        self.root = None;
        self.due = None;
        self.message.clear();
        self.doc = id.map(|id| Current {
            id,
            language: language.to_owned(),
            place: Value::Null,
            read: None,
            changed: 0,
        });
        match id {
            Some(_) => self.due = Some(Instant::now()),
            None => {
                self.message = self.link.host.tr("outline.none").to_owned();
                self.render();
            }
        }
    }

    /// Takes the place of the caret, and reads the document again after a change.
    fn follow(&mut self, p: &Value) {
        let Some(id) = p["document"].as_u64() else {
            return;
        };
        self.caret = (id, caret(&p["selections"]));
        let revision = p["revision"].as_u64().unwrap_or(0);
        match &mut self.doc {
            Some(doc) if doc.id == id && doc.read.is_some_and(|read| revision > read) => {
                if doc.changed != revision {
                    doc.changed = revision;
                    self.due = Some(Instant::now() + SETTLE);
                }
            }
            _ => self.mark(),
        }
    }

    /// Reads the document again and keeps the open containers.
    fn read(&mut self) {
        let host = self.link.host.clone();
        let Some(doc) = &mut self.doc else { return };
        let reply = host.request(
            "winc/getEditor",
            json!({"text":true}),
            READ_TIMEOUT,
            &Default::default(),
        );
        let first = doc.read.is_none();
        self.target = None;
        let editor = reply.unwrap_or_else(|e| {
            let error = e.to_value(host.messages());
            self.message = error["message"].as_str().unwrap_or_default().to_owned();
            json!({"document":doc.id})
        });
        if editor["document"] != doc.id {
            self.doc = None;
            self.message = host.tr("outline.none").to_owned();
            return self.render();
        }
        doc.read = Some(editor["revision"].as_u64().unwrap_or(0));
        if let Some(text) = editor["text"].as_str() {
            doc.place = json!({"path":editor["path"],"remote":editor["remote"]});
            self.caret = (doc.id, caret(&editor["selections"]));
            let name = editor["name"].as_str().unwrap_or_default();
            match read::read(text, &doc.language, read::has_lines(name)) {
                Ok((root, _)) => {
                    self.message = host.tr("outline.empty").to_owned();
                    if self.root.is_none() {
                        let kept = self.kept.remove(&doc.id);
                        self.open = kept.unwrap_or_else(|| Open::first(&root));
                    }
                    self.root = Some(root);
                }
                Err(problem) if problem.key == "empty" => {
                    self.message = host.tr("empty").to_owned();
                    self.root = None;
                }
                Err(problem) => self.message = explain(&host, &problem),
            }
        }
        match first {
            true => {
                self.render();
                self.reveal();
            }
            false => self.draw(),
        }
    }

    /// The tree with an identifier of its own for each document, so that each keeps its place.
    fn tree(&mut self) -> Value {
        self.rows.clear();
        self.nodes.clear();
        if let Some(root) = self.root.take() {
            let depth = self.open.depth(&root, &mut Path::new());
            let grid = Grid::new(self.width, depth);
            self.walk(&root, &mut Path::new(), &mut Vec::new(), grid);
            self.root = Some(root);
        }
        self.marked = self.current();
        if let Some(i) = self.marked {
            self.nodes[i]["children"][1]["selected"] = json!(true);
        }
        let id = self.doc.as_ref().map_or(0, |doc| doc.id);
        let mut tree = json!({"type":"box","id":format!("t{id}"),"grow":true,"gap":0});
        tree["children"] = match self.nodes.is_empty() {
            true => json!([muted(&*self.message)]),
            false => json!(self.nodes),
        };
        tree
    }

    /// Draws the outline of another document.
    fn render(&mut self) {
        let tree = self.tree();
        self.link.render(json!([tree]));
    }

    fn draw(&mut self) {
        let tree = self.tree();
        self.update(&tree);
    }

    fn update(&self, node: &Value) {
        let (page, tab) = (&self.link.page, self.link.tab);
        let p = json!({"page":page,"tab":tab,"id":node["id"],"node":node});
        self.link.host.notify("winc/update", p);
    }

    /// The row of the value at the caret, or of the closest container around it with a row.
    fn current(&self) -> Option<usize> {
        let (id, caret) = self.caret;
        self.doc.as_ref().filter(|doc| doc.id == id)?;
        let path = match &self.target {
            Some((path, at)) if *at == caret => path.clone(),
            _ => locate(self.root.as_ref()?, caret),
        };
        (1..=path.len()).rev().find_map(|depth| {
            let same = |row: &Row| matches!(row, Row::Value(other) if other[..] == path[..depth]);
            self.rows.iter().position(same)
        })
    }

    /// Moves the mark to the row at the caret and scrolls to it.
    fn mark(&mut self) {
        let row = self.current();
        let last = std::mem::replace(&mut self.marked, row);
        if row == last {
            return;
        }
        for (i, selected) in [(last, false), (row, true)] {
            if let Some(node) = i.and_then(|i| self.nodes.get_mut(i)) {
                let name = &mut node["children"][1];
                name["selected"] = json!(selected);
                let name = name.clone();
                self.update(&name);
            }
        }
        self.reveal();
    }

    /// Scrolls to the row at the caret.
    fn reveal(&self) {
        if let Some(i) = self.marked {
            let (page, tab) = (&self.link.page, self.link.tab);
            let row = json!({"page":page,"tab":tab,"id":format!("r{i}")});
            self.link.host.request_then("winc/reveal", row, |_, _| {});
        }
    }

    /// Adds the rows below `node`, which is at `path`. `lines` holds for each level above whether
    /// more rows of it follow.
    fn walk(&mut self, node: &Node, path: &mut Path, lines: &mut Vec<bool>, grid: Grid) {
        let shown = self.open.shown(path, node);
        let shown = shown.unwrap_or(0..node.len().min(STEP));
        let left = node.len() - shown.end;
        self.rest(
            Row::Before(path.clone()),
            "before",
            shown.start,
            lines,
            grid,
        );
        for i in shown.clone() {
            let Some((seg, child)) = node.child(i) else {
                break;
            };
            if self.rows.len() >= MAX_ROWS {
                return;
            }
            if let Some(more) = lines.last_mut() {
                *more = i + 1 < shown.end || left > 0;
            }
            path.push(seg);
            let open = (child.len() > 0).then(|| self.open.shown(path, child).is_some());
            let max = self.columns(lines.len(), grid);
            let spans = label(&path[path.len() - 1], child, max);
            let branch = grid.draw(self.rows.len(), Some(child), open, lines);
            self.row(Row::Value(path.clone()), branch, spans);
            if open == Some(true) {
                lines.push(false);
                self.walk(child, path, lines, grid);
                lines.pop();
            }
            path.pop();
        }
        if let Some(more) = lines.last_mut() {
            *more = false;
        }
        self.rest(Row::More(path.clone()), "more", left, lines, grid);
    }

    /// Characters of the name of a row with `depth` lines.
    fn columns(&self, depth: usize, grid: Grid) -> usize {
        let left = self.width.saturating_sub(grid.width(depth) + MARGIN);
        (left / CHARACTER).max(MIN_COLUMNS)
    }

    fn row(&mut self, row: Row, branch: Value, spans: Vec<Value>) {
        self.nodes
            .push(json!({"type":"box","direction":"row","gap":0,"children":[
                branch,
                {"type":"box","id":format!("r{}", self.rows.len()),"click":true,"gap":0,
                 "children":[{"type":"text","mono":true,"spans":spans}]},
            ]}));
        self.rows.push(row);
    }

    /// Adds `row` for the `n` values that are not shown, if there are any.
    fn rest(&mut self, row: Row, key: &str, n: usize, lines: &[bool], grid: Grid) {
        if n > 0 && self.rows.len() < MAX_ROWS {
            let messages = self.link.host.messages();
            let text = messages.format(key, &[("n", &n.to_string())]);
            let branch = grid.draw(self.rows.len(), None, None, lines);
            let spans = vec![json!({"text":text,"dim":true,"italic":true})];
            self.row(row, branch, spans);
        }
    }

    /// A click on the arrow of a row (`a1`) opens or closes it. A click on its name (`r1`) or icon
    /// (`i1`) goes to the value.
    fn click(&mut self, id: &str) {
        let Some((kind, Ok(i))) = id.split_at_checked(1).map(|(k, n)| (k, n.parse::<usize>()))
        else {
            return;
        };
        let (Some(root), Some(doc), Some(row)) = (&self.root, &self.doc, self.rows.get(i)) else {
            return;
        };
        let (Row::Value(path) | Row::More(path) | Row::Before(path)) = row;
        let Some(node) = root.at_path(path) else {
            return;
        };
        match row {
            Row::Value(_) if kind != "a" && is_file(&doc.place) => {
                self.target = Some((path.clone(), node.at));
                return open_file(&self.link.host, &doc.place, node.at);
            }
            Row::Value(_) => self.open.toggle(path, node),
            Row::More(_) => drop(self.open.extend(path, node, false)),
            Row::Before(_) => drop(self.open.extend(path, node, true)),
        }
        self.draw();
    }
}

/// The name of a value, and for an item of a list what tells it apart, in `max` columns.
fn label(seg: &Seg, node: &Node, max: usize) -> Vec<Value> {
    let i = match seg {
        Seg::Key(key) => return vec![json!(named(key, max))],
        Seg::Index(i) => i.to_string(),
    };
    let left = max.saturating_sub(i.len() + 2);
    let text = match node.is_container() {
        true => title(node),
        false => Some(named(&write::plain(node), left)),
    };
    let mut spans = vec![json!({"text":i,"dim":true})];
    if let Some(text) = text {
        spans.push(json!(format!("\u{a0}\u{a0}{}", clip(&text, left))));
    }
    spans
}
