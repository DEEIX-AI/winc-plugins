//! The outline of the document in the editor, a section below the file tree.

use crate::open::{Open, STEP};
use crate::page::{Link, MAX_ROWS, Row, clip, explain, is_file, muted, named, open_file, title};
use crate::read::{self, LANGUAGES};
use crate::value::{Kind, Node, Path, Seg, show};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How long a document must be left alone before it is read again.
const SETTLE: Duration = Duration::from_millis(300);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Winc's native tree nesting limit.
const MAX_DEPTH: usize = 32;
/// Maximum characters kept in a tree item's primary label and muted detail.
const MAX_LABEL: usize = 200;
const MAX_DETAIL: usize = 120;
/// Maximum raw path length used directly as a tree item identifier.
const MAX_RAW_ID: usize = 256;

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
    /// Visible rows indexed by their native tree item identifier.
    rows: HashMap<String, Row>,
    /// Visible value paths mapped to their tree item identifier for O(depth) caret matching.
    paths: HashMap<Path, String>,
    /// Total rows emitted in the current tree.
    row_count: usize,
    /// Cached top-level `items` array for lightweight selection updates.
    items: Value,
    /// Whether the current rendered page contains a tree node and a truncation footer.
    rendered_tree: bool,
    rendered_capped: bool,
    /// The item identifier of the value at the caret.
    marked: Option<String>,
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
    if way.is_empty() {
        // The document itself has no row.
    } else if node.at.0 > 0 && node.at <= caret {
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

/// Deterministic compact item identifier for `path` with a single-character kind prefix.
fn item_id(prefix: char, path: &[Seg]) -> String {
    let raw = show(path);
    if raw.len() <= MAX_RAW_ID {
        return format!("{prefix}:{raw}");
    }
    let (mut h1, mut h2) = (0xcbf2_9ce4_8422_2325_u64, 0x8422_2325_cbf2_9ce4_u64);
    for b in raw.as_bytes() {
        h1 ^= u64::from(*b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 = h2.wrapping_mul(0x0100_0000_01b3) ^ u64::from(*b);
    }
    format!("{prefix}:h{h1:016x}{h2:016x}")
}

/// Plugin icon asset path for the type of `node`.
fn icon(node: &Node) -> &'static str {
    match node.kind {
        Kind::Map(_) => "icons/object.svg",
        Kind::List(_) => "icons/array.svg",
        Kind::Text(_) => "icons/string.svg",
        Kind::Number(_) => "icons/number.svg",
        Kind::Bool(_) => "icons/bool.svg",
        Kind::Null => "icons/null.svg",
    }
}

/// Concise single-line preview of a scalar value.
fn scalar_preview(node: &Node, max: usize) -> String {
    match &node.kind {
        Kind::Text(text) => named(text, max),
        Kind::Number(n) => clip(n, max),
        Kind::Bool(b) => if *b { "true" } else { "false" }.to_owned(),
        Kind::Null => "null".to_owned(),
        Kind::List(_) | Kind::Map(_) => String::new(),
    }
}

/// Primary label and muted detail for a row. Secret documents (`.env`) omit scalar values.
fn label(seg: &Seg, node: &Node, secret: bool) -> (String, String) {
    match seg {
        Seg::Key(key) => {
            let text = named(key, MAX_LABEL);
            let detail = if node.is_container() || secret {
                String::new()
            } else {
                scalar_preview(node, MAX_DETAIL)
            };
            (text, detail)
        }
        Seg::Index(i) => {
            let index = format!("[{i}]");
            if secret {
                return (index, String::new());
            }
            if node.is_container() {
                match title(node) {
                    Some(t) => (named(&t, MAX_LABEL), index),
                    None => (index, String::new()),
                }
            } else {
                (scalar_preview(node, MAX_LABEL), index)
            }
        }
    }
}

impl Outline {
    pub fn new(link: Link) -> Self {
        Self {
            link,
            doc: None,
            root: None,
            message: String::new(),
            open: Open::default(),
            kept: HashMap::new(),
            caret: (0, (1, 1)),
            target: None,
            rows: HashMap::new(),
            paths: HashMap::new(),
            row_count: 0,
            items: Value::Array(Vec::new()),
            rendered_tree: false,
            rendered_capped: false,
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
                "winc/change" => self.change(&p),
                "winc/click" => self.click(p["item"].as_str().unwrap_or_default()),
                _ => {}
            }
        }
    }

    fn tree_id(&self) -> String {
        format!("t{}", self.doc.as_ref().map_or(0, |doc| doc.id))
    }

    fn secret(&self) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|doc| doc.language == "dotenv")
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
        if let Some(doc) = self.doc.take()
            && self.root.is_some()
        {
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
            false => {
                let last = self.marked.clone();
                self.draw();
                if self.marked != last {
                    self.reveal();
                }
            }
        }
    }

    /// Rebuilds the cached tree items and lookup maps from `self.root`.
    fn rebuild(&mut self) {
        self.rows.clear();
        self.paths.clear();
        self.row_count = 0;
        let secret = self.secret();
        let items = if let Some(root) = self.root.take() {
            let items = self.walk(&root, &mut Path::new(), 0, secret);
            self.root = Some(root);
            items
        } else {
            Vec::new()
        };
        self.items = Value::Array(items);
        self.marked = self.current();
    }

    /// Native `tree` node with the current cached items and selection.
    fn tree_node(&self) -> Value {
        json!({
            "type": "tree",
            "id": self.tree_id(),
            "items": self.items,
            "selected": self.marked,
        })
    }

    /// Draws the outline of another document, or when the top-level layout changes.
    fn render(&mut self) {
        self.rebuild();
        self.render_page();
    }

    fn draw(&mut self) {
        self.rebuild();
        let has_tree = self.items.as_array().is_some_and(|items| !items.is_empty());
        let capped = self.row_count >= MAX_ROWS;
        if has_tree != self.rendered_tree || capped != self.rendered_capped || !has_tree {
            self.render_page();
            return;
        }
        let tree = self.tree_node();
        self.update(&tree);
    }

    fn render_page(&mut self) {
        let has_tree = self.items.as_array().is_some_and(|items| !items.is_empty());
        let capped = self.row_count >= MAX_ROWS;
        self.rendered_tree = has_tree;
        self.rendered_capped = capped;
        let nodes = if !has_tree {
            json!([muted(&*self.message)])
        } else if capped {
            let text = self.link.host.tr("outline.rows");
            json!([self.tree_node(), muted(text)])
        } else {
            json!([self.tree_node()])
        };
        self.link.render(nodes);
    }

    fn update(&self, node: &Value) {
        let (page, tab) = (&self.link.page, self.link.tab);
        let p = json!({"page":page,"tab":tab,"id":node["id"],"node":node});
        self.link.host.notify("winc/update", p);
    }

    /// The item identifier of the value at the caret, or of the closest visible container.
    fn current(&self) -> Option<String> {
        let (id, caret) = self.caret;
        self.doc.as_ref().filter(|doc| doc.id == id)?;
        let path = match &self.target {
            Some((path, at)) if *at == caret => path.clone(),
            _ => locate(self.root.as_ref()?, caret),
        };
        (1..=path.len())
            .rev()
            .find_map(|depth| self.paths.get(&path[..depth]).cloned())
    }

    /// Moves the selection to the row at the caret and scrolls to it.
    fn mark(&mut self) {
        if !self.rendered_tree {
            return;
        }
        let next = self.current();
        if next == self.marked {
            return;
        }
        self.marked = next;
        let tree = self.tree_node();
        self.update(&tree);
        self.reveal();
    }

    /// Scrolls the tree to the row at the caret.
    fn reveal(&self) {
        if self.rendered_tree && self.marked.is_some() {
            let (page, tab) = (&self.link.page, self.link.tab);
            let row = json!({"page":page,"tab":tab,"id":self.tree_id()});
            self.link.host.request_then("winc/reveal", row, |_, _| {});
        }
    }

    /// Builds the native tree items below `node`, which is at `path`.
    fn walk(&mut self, node: &Node, path: &mut Path, depth: usize, secret: bool) -> Vec<Value> {
        let shown = self.open.shown(path, node);
        let shown = shown.unwrap_or(0..node.len().min(STEP));
        let left = node.len() - shown.end;
        let mut out = Vec::new();
        if let Some(before) = self.rest(Row::Before(path.clone()), 'b', "before", path, shown.start)
        {
            out.push(before);
        }
        for i in shown.clone() {
            let Some((seg, child)) = node.child(i) else {
                break;
            };
            if self.row_count >= MAX_ROWS {
                break;
            }
            path.push(seg);
            let id = item_id('v', path);
            let (text, detail) = label(&path[path.len() - 1], child, secret);
            let mut item = json!({
                "id": id,
                "text": text,
                "icon": icon(child),
            });
            if !detail.is_empty() {
                item["detail"] = json!(detail);
            }
            if child.is_container() {
                item["count"] = json!(child.len());
            }
            self.row_count += 1;
            self.paths.insert(path.clone(), id.clone());
            self.rows.insert(id, Row::Value(path.clone()));

            if child.len() > 0 && depth + 1 < MAX_DEPTH {
                let open = self.open.shown(path, child).is_some();
                item["expandable"] = json!(true);
                item["expanded"] = json!(open);
                if open {
                    let children = self.walk(child, path, depth + 1, secret);
                    if !children.is_empty() {
                        item["items"] = Value::Array(children);
                    }
                }
            }
            out.push(item);
            path.pop();
        }
        if let Some(more) = self.rest(Row::More(path.clone()), 'm', "more", path, left) {
            out.push(more);
        }
        out
    }

    /// Builds a pagination item for the `n` values that are not shown, if any.
    fn rest(&mut self, row: Row, prefix: char, key: &str, path: &[Seg], n: usize) -> Option<Value> {
        if n == 0 || self.row_count >= MAX_ROWS {
            return None;
        }
        let messages = self.link.host.messages();
        let text = messages.format(key, &[("n", &n.to_string())]);
        let id = item_id(prefix, path);
        self.row_count += 1;
        self.rows.insert(id.clone(), row);
        Some(json!({"id": id, "text": text}))
    }

    /// Syncs lazy expansion state when Winc opens or closes a container row.
    fn change(&mut self, p: &Value) {
        if p["property"].as_str() != Some("expanded") {
            return;
        }
        let (Some(id), Some(open)) = (p["item"].as_str(), p["value"].as_bool()) else {
            return;
        };
        let (Some(root), Some(Row::Value(path))) = (&self.root, self.rows.get(id)) else {
            return;
        };
        let path = path.clone();
        let Some(node) = root.at_path(&path) else {
            return;
        };
        if self.open.set(&path, node, open) {
            self.draw();
        }
    }

    /// Jumps to a clicked value in the editor, or expands a paginated slice.
    fn click(&mut self, id: &str) {
        let (Some(root), Some(doc), Some(row)) = (&self.root, &self.doc, self.rows.get(id)) else {
            return;
        };
        match row.clone() {
            Row::Value(path) => {
                let Some(node) = root.at_path(&path) else {
                    return;
                };
                if is_file(&doc.place) {
                    self.target = Some((path, node.at));
                    self.marked = Some(id.to_owned());
                    open_file(&self.link.host, &doc.place, node.at);
                }
            }
            Row::More(path) => {
                if let Some(node) = root.at_path(&path) {
                    self.open.extend(&path, node, false);
                    self.draw();
                }
            }
            Row::Before(path) => {
                if let Some(node) = root.at_path(&path) {
                    self.open.extend(&path, node, true);
                    self.draw();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_formats_map_members_list_items_and_hides_secrets() {
        let str_node = Node::from("stable");
        assert_eq!(
            label(&Seg::Key("channel".into()), &str_node, false),
            ("channel".into(), "stable".into())
        );
        assert_eq!(
            label(&Seg::Key("API_KEY".into()), &str_node, true),
            ("API_KEY".into(), String::new())
        );
        assert_eq!(
            label(&Seg::Index(0), &Node::from("rustfmt"), false),
            ("rustfmt".into(), "[0]".into())
        );
        let titled = Node::from(Kind::Map(vec![("name".into(), Node::from("server"))]));
        assert_eq!(
            label(&Seg::Index(2), &titled, false),
            ("server".into(), "[2]".into())
        );
        let anon = Node::from(Kind::Map(vec![("port".into(), Node::from(8080_i64))]));
        assert_eq!(
            label(&Seg::Index(1), &anon, false),
            ("[1]".into(), String::new())
        );
    }

    #[test]
    fn item_id_stays_short_and_distinct_for_long_paths() {
        let short = vec![Seg::Key("toolchain".into()), Seg::Index(0)];
        assert_eq!(item_id('v', &short), "v:$.toolchain[0]");
        assert_ne!(item_id('v', &short), item_id('m', &short));

        let long_a = vec![Seg::Key("a".repeat(300)), Seg::Index(0)];
        let long_b = vec![Seg::Key("a".repeat(300)), Seg::Index(1)];
        let id_a = item_id('v', &long_a);
        let id_b = item_id('v', &long_b);
        assert!(id_a.len() <= 40);
        assert_ne!(id_a, id_b);
        assert_eq!(id_a, item_id('v', &long_a));
    }
}
