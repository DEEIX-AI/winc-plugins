//! What a tab shows, shared by its thread and the message loop. The message loop switches views and
//! keeps the typed text without waiting for a statement that is running.
//!
//! The region of a view takes the height between its controls and the bottom line and scrolls its
//! content, so the size of the content moves nothing.

use crate::db::Stop;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;
use winc_plugin::Host;

/// How long an event runs before the tab shows that it is busy.
const BUSY_AFTER: Duration = Duration::from_millis(300);
/// The height of a button in logical pixels.
pub const BUTTON: u32 = 28;
/// The width of a page of the usual width and of a wide one in a window with enough space. A page
/// opens with the usual width and becomes wide with its first content.
const USUAL: u64 = 720;
const WIDE: u64 = 1200;
/// How long a page keeps its size before its content is fitted to it. Winc reports the sizes of a
/// page that is being resized at least 100 ms apart.
const RESIZED_AFTER: Duration = Duration::from_millis(200);
/// The space at both sides of a table cell in logical pixels.
const CELL: usize = 18;
/// The least width of a column with longer text. Winc breaks the text of a wider column into lines.
const WRAP: usize = 115;
/// Spaces that are wider than a page.
const FILLER: usize = 600;

/// The tabs of a page.
const TABS: [&str; 3] = ["tab.data", "tab.structure", "tab.query"];
pub const DATA: usize = 0;
pub const QUERY: usize = 2;

pub struct Link {
    pub host: Host,
    pub page: &'static str,
    pub tab: u64,
    /// Stops the statement that is running.
    pub stop: Mutex<Option<Stop>>,
    /// Clicks and entered text with a lower number are dropped.
    skip: AtomicU64,
    shown: Mutex<Shown>,
    /// The tab of the result page while it is open.
    pub output: Mutex<Option<u64>>,
    /// Whether the panes are being arranged for the result page.
    pub arranging: AtomicBool,
    /// Whether the result page opens in the only pane.
    pub single: AtomicBool,
    /// Whether the query was run from its field.
    pub typing: AtomicBool,
}

/// The rows of a table as they are shown.
#[derive(Default)]
pub struct Data {
    /// The dropdown for the order, or `None` when the columns are unknown.
    pub sort: Option<Value>,
    /// Whether no column can be searched.
    pub unsearchable: bool,
    /// The number of the region. A new one starts at the first row.
    pub region: u64,
    pub body: Vec<Value>,
    pub note: String,
    pub pager: Vec<Value>,
}

/// The state of the page that outlives a single event.
#[derive(Default)]
pub struct Shown {
    /// The number of the event being handled, or `None` while the tab is idle.
    job: Option<u64>,
    /// Whether the bottom line says that the tab is busy.
    working: bool,
    rendered: bool,
    /// The controls above the tabs. The dropdown for the order goes before the last ones.
    pub head: Vec<Value>,
    /// The open tab.
    pub view: usize,
    pub data: Option<Data>,
    pub structure: Option<Vec<Value>>,
    /// The text in the filter field, applied on Enter or with the next change of the rows.
    pub filter: String,
    /// Counts the tables shown. A field keeps its own text under one id.
    pub filter_id: u64,
    /// The text of the query field.
    pub sql: String,
    /// Counts the texts put into the query field.
    pub sql_id: u64,
    /// The size of the page.
    pub size: Size,
    /// The size of the result page.
    pub result_size: Size,
    /// The name of the open database.
    pub title: String,
    /// Whether a query is running.
    pub running: bool,
    /// The result of the last query and the line below it.
    pub result: Vec<Value>,
    pub note: String,
}

/// The width and height of a page.
#[derive(Clone, Copy, Default)]
pub struct Size {
    /// The size that the content is fitted to.
    fit: (u64, u64),
    /// The size that Winc told last.
    last: (u64, u64),
    /// The most width and height while the page is being resized.
    most: Option<(u64, u64)>,
    /// Counts the sizes.
    count: u64,
}

impl Size {
    /// The size of a page that has opened with the parameters `p`.
    pub fn opened(p: &Value) -> Self {
        let mut size = Self::default();
        size.resized(p);
        if size.last.0 == USUAL {
            size.last.0 = WIDE;
        }
        size.settle();
        size
    }

    /// Keeps the size from the event `p`. Whether it is a new one.
    fn resized(&mut self, p: &Value) -> bool {
        let side = |key: &str, last| p[key].as_f64().map_or(last, |side| side.round() as u64);
        let (width, height) = (side("width", self.last.0), side("height", self.last.1));
        if (width, height) == self.last {
            return false;
        }
        let most = self.most.unwrap_or(self.fit);
        self.most = Some((most.0.max(width), most.1.max(height)));
        self.last = (width, height);
        self.count += 1;
        true
    }

    /// Takes the last size as the one to fit the content to.
    fn settle(&mut self) {
        (self.fit, self.most) = (self.last, None);
    }
}

/// The value of `mutex`, also after a panic while it was locked.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn muted(text: &str) -> Value {
    json!({"type":"text","muted":true,"text":text})
}

pub fn error(text: &str) -> Value {
    json!({"type":"text","tone":"error","text":text})
}

pub fn column(gap: u32, children: Value) -> Value {
    json!({"type":"box","gap":gap,"children":children})
}

pub fn row(gap: u32, children: Value) -> Value {
    json!({"type":"box","direction":"row","gap":gap,"children":children})
}

/// A square ghost button with only an icon.
pub fn icon(id: &str, icon: &str, text: &str) -> Value {
    json!({"type":"button","id":id,"icon":icon,"compact":true,"subtle":true,"text":text,"tooltip":text})
}

/// A line of text at the middle of the buttons beside it.
pub fn beside(text: &str) -> Value {
    column(4, json!([column(0, json!([])), muted(text)]))
}

/// An invisible image that takes `width` of a row and keeps it at least `height` high.
pub fn space(width: u32, height: u32) -> Value {
    let source = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"/>";
    json!({"type":"svg","source":source,"width":width,"height":height,"alt":""})
}

/// The width of `text` in a table cell in logical pixels, rounded up a little.
fn text_width(text: &str) -> usize {
    let line = |line: &str| {
        let tenths = line.chars().map(|c| match c {
            '\u{200d}' | '\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}' => 0,
            'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '|' | '!' | '\'' => 28,
            ' ' | 'f' | 't' | 'r' | '/' | '\\' | '(' | ')' | '[' | ']' | '{' | '}' => 38,
            '-' | '1' | '*' | '"' => 52,
            'a' | 'c' | 'k' | 's' | 'v' | 'x' | 'y' | 'z' | 'J' | '?' => 60,
            'm' | 'w' | 'G' | 'M' | 'O' | 'Q' | 'W' | '@' | '%' => 97,
            'a'..='z' | 'E' | 'F' | 'L' | '_' => 66,
            'A'..='Z' | '&' => 82,
            '\0'..='~' => 71,
            '\u{7f}'..='\u{10ff}' => 74,
            _ => 119,
        });
        tenths.sum::<usize>().div_ceil(10)
    };
    text.lines().map(line).max().unwrap_or_default()
}

/// Makes a table node fill the page with spaces in its header, which do not wrap onto a second
/// line. They widen the widest column of text, or an empty last column when all text is short. That
/// column has to become the widest one: Winc shares the space equally between the columns that are
/// not complete, so that a wider column would be broken into lines.
fn fill(table: &mut Value, width: usize) {
    let text = |cell: &Value| text_width(cell.as_str().or(cell["text"].as_str()).unwrap_or(""));
    let rows = table["head"].as_array().into_iter().flatten();
    let rows = rows.chain(table["body"].as_array().into_iter().flatten());
    let mut widths = Vec::new();
    for row in rows.filter_map(Value::as_array) {
        widths.resize(row.len().max(widths.len()), 0);
        for (widest, cell) in widths.iter_mut().zip(row) {
            *widest = text(cell).max(*widest);
        }
    }
    let Some(head) = table["head"][0].as_array_mut() else {
        return;
    };
    let total: usize = widths.iter().map(|w| w + CELL).sum();
    let least = widths.iter().copied().fold(WRAP, usize::max);
    // The header of a column that is not aligned to the left is an object.
    let widest = (0..head.len())
        .filter(|i| head[*i].is_string())
        .max_by_key(|i| widths[*i]);
    let text = widest.map_or(0, |i| widths[i]);
    let spaces = " ".repeat(FILLER);
    if text < WRAP && total + CELL + least <= width {
        head.push(spaces.into());
    } else if let Some(i) = widest
        && total - text + least <= width
    {
        head[i] = (head[i].as_str().unwrap_or_default().to_owned() + &spaces).into();
    }
}

/// Fits the tables in `node` to the `width` of the node.
fn fit(node: &mut Value, width: usize) {
    if node["type"] == "table" {
        return fill(node, width);
    }
    let gap = node["gap"].as_u64().unwrap_or_default() as usize;
    let row = node["direction"] == "row";
    if let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) {
        let boxes = if row { children.len().max(1) } else { 1 };
        let width = (width / boxes).saturating_sub(gap * (boxes - 1));
        children.iter_mut().for_each(|child| fit(child, width));
    }
}

/// `nodes` with their tables fitted to a page of `size`.
pub fn fitted(nodes: &[Value], size: &Size) -> Vec<Value> {
    let mut nodes = nodes.to_vec();
    (nodes.iter_mut()).for_each(|node| fit(node, size.fit.0 as usize));
    nodes
}

/// Shows `text` as an error outside the page.
pub fn alarm(host: &Host, text: &str) {
    host.notify("winc/notify", json!({"message":text,"level":"error"}));
}

impl Shown {
    /// 1px hairline divider at rest, seamlessly becoming a 2px zero-shift loading bar while busy.
    pub fn divider(&self) -> Value {
        let mut node = if self.working {
            json!({"type":"progress","value":null})
        } else {
            json!({"type":"separator"})
        };
        node["id"] = "divider".into();
        node
    }

    /// The box that shows Cancel while a cancellable job runs, or else shows `note`.
    pub fn status(&self, link: &Link, note: &str) -> Value {
        let children = if self.working && lock(&link.stop).is_some() {
            let text = link.host.tr("cancel");
            json!([{"type":"button","id":"cancel","icon":"winc:stop","subtle":true,"text":text}])
        } else if note.is_empty() {
            json!([])
        } else {
            json!([beside(note)])
        };
        json!({"type":"box","id":"status","children":children})
    }

    /// The nodes in the region of the open view, except for the query field.
    fn body(&self) -> &[Value] {
        match self.view {
            DATA => self.data.as_ref().map_or(&[], |data| &data.body),
            QUERY => &[],
            _ => self.structure.as_deref().unwrap_or_default(),
        }
    }

    fn note(&self) -> &str {
        match (self.view, &self.data) {
            (DATA, Some(data)) => &data.note,
            _ => "",
        }
    }

    /// The main scrolling region and optional compact bottom status/pager bar.
    fn content(&self, link: &Link) -> Value {
        let region = |id: &str, body: &[Value]| json!({"type":"box","id":id,"grow":true,"gap":12,"children":body});
        let none = Data::default();
        let mut children = Vec::new();
        let mut pager: &[Value] = &[];
        match self.view {
            DATA => {
                let data = self.data.as_ref().unwrap_or(&none);
                let id = format!("rows-{}", data.region);
                children.push(region(&id, &fitted(self.body(), &self.size)));
                pager = &data.pager;
            }
            QUERY => {
                let field = json!({"type":"code","id":format!("sql-{}", self.sql_id),
                    "language":"sql","editable":true,"text":self.sql});
                let mut editor = region("below", &[field]);
                editor["style"] = "card".into();
                editor["click"] = true.into();
                children.push(editor);
            }
            _ => {
                children.push(region("structure", &fitted(self.body(), &self.size)));
            }
        }
        let note = self.note();
        let has_footer =
            !note.is_empty() || !pager.is_empty() || (self.working && lock(&link.stop).is_some());
        if has_footer {
            let mut line = vec![row(0, json!([self.status(link, note), space(1, BUTTON)]))];
            line.extend_from_slice(pager);
            children.push(column(
                8,
                json!([{"type":"separator"}, row(8, json!(line))]),
            ));
        } else {
            children.push(self.status(link, ""));
        }
        json!({"type":"box","grow":true,"gap":10,"children":children})
    }

    /// The whole page of an open database: one single clean 28px header bar above the active view.
    fn page(&self, link: &Link) -> Value {
        let tr = |key| link.host.tr(key);
        let switcher = json!({
            "type": "select",
            "kind": "buttons",
            "id": "view",
            "options": TABS.map(tr),
            "value": self.view
        });
        // `self.head` holds [object_or_empty, refresh, disconnect?].
        let mut bar = vec![switcher];
        if let Some(first) = self.head.first() {
            bar.push(first.clone());
        }
        bar.push(column(0, json!([])));
        match self.view {
            DATA => {
                let unsearchable = self.data.as_ref().is_some_and(|d| d.unsearchable);
                bar.push(json!({
                    "type": "input",
                    "id": format!("filter-{}", self.filter_id),
                    "placeholder": tr("filter"),
                    "tooltip": tr("filter.tip"),
                    "value": self.filter,
                    "disabled": unsearchable
                }));
                if let Some(sort) = self.data.as_ref().and_then(|d| d.sort.as_ref()) {
                    bar.push(sort.clone());
                }
            }
            QUERY => {
                bar.push(icon("load", "winc:file-code", tr("load")));
                bar.push(json!({
                    "type": "button",
                    "id": "run",
                    "icon": "winc:run",
                    "text": tr("run"),
                    "tooltip": "Shift+Enter",
                    "primary": true
                }));
            }
            _ => {}
        }
        if self.head.len() > 1 {
            bar.extend_from_slice(&self.head[1..]);
        }
        json!({"type":"box","id":"all","grow":true,"gap":10,"children":[
            column(8, json!([row(8, json!(bar)), self.divider()])),
            self.content(link),
        ]})
    }
}

impl Link {
    pub fn new(host: Host, page: &'static str, tab: u64) -> Self {
        Self {
            host,
            page,
            tab,
            stop: Mutex::default(),
            skip: AtomicU64::default(),
            shown: Mutex::default(),
            output: Mutex::default(),
            arranging: AtomicBool::default(),
            single: AtomicBool::default(),
            typing: AtomicBool::default(),
        }
    }

    pub fn send(&self, method: &str, mut params: Value) {
        params["page"] = self.page.into();
        params["tab"] = self.tab.into();
        self.host.notify(method, params);
    }

    pub fn shown(&self) -> MutexGuard<'_, Shown> {
        lock(&self.shown)
    }

    fn update(&self, id: &str, node: Value) {
        self.send("winc/update", json!({"id":id,"node":node}));
    }

    /// Shows a whole page as the result of the current event.
    pub fn render(&self, wide: bool, nodes: impl FnOnce(&Shown) -> Value) {
        let mut shown = self.shown();
        (shown.job, shown.working, shown.rendered) = (None, false, true);
        if std::mem::take(&mut shown.running) {
            self.show_result(&shown);
        }
        let mut params = json!({"nodes":nodes(&shown)});
        if wide {
            params["width"] = "wide".into();
        }
        self.send("winc/render", params);
    }

    /// Shows an open database.
    pub fn browse(&self) {
        self.render(true, |shown| json!([shown.page(self)]));
    }

    /// Opens the tab `index` with what is known of it.
    pub fn switch(&self, index: &Value) {
        if let Some(index) = index.as_u64().filter(|n| *n < TABS.len() as u64) {
            let mut shown = self.shown();
            shown.view = index as usize;
            self.update("all", shown.page(self));
        }
    }

    /// Keeps the size of the page from an event and fits the page to it.
    pub fn resized(self: &Arc<Self>, p: &Value) {
        let mut shown = self.shown();
        if !shown.size.resized(p) {
            return;
        }
        let count = shown.size.count;
        self.settled(move |link, shown| {
            if shown.size.count != count {
                return;
            }
            let before = fitted(shown.body(), &shown.size);
            shown.size.settle();
            let changed = fitted(shown.body(), &shown.size) != before;
            if changed && !shown.head.is_empty() {
                link.update("all", shown.page(link));
            }
        });
    }

    /// Keeps the size of the result page from an event and fits the result to it.
    pub fn result_resized(self: &Arc<Self>, p: &Value) {
        let mut shown = self.shown();
        if !shown.result_size.resized(p) {
            return;
        }
        let count = shown.result_size.count;
        self.settled(move |link, shown| {
            if shown.result_size.count != count {
                return;
            }
            let before = fitted(&shown.result, &shown.result_size);
            shown.result_size.settle();
            if fitted(&shown.result, &shown.result_size) != before {
                link.show_result(shown);
            }
        });
    }

    /// Runs `then` after a moment in which a page that is still being resized gets another size.
    fn settled(self: &Arc<Self>, then: impl FnOnce(&Self, &mut Shown) + Send + 'static) {
        let link = self.clone();
        thread::spawn(move || {
            thread::sleep(RESIZED_AFTER);
            then(&link, &mut link.shown());
        });
    }

    /// Forgets everything shown except the size of the pages.
    pub fn reset(&self) {
        let mut shown = self.shown();
        *shown = Shown {
            size: shown.size,
            result_size: shown.result_size,
            ..Default::default()
        };
    }

    /// Puts the cursor at the end of the query field.
    pub fn focus(&self) {
        let id = format!("sql-{}", self.shown().sql_id);
        let params = json!({"page":self.page,"tab":self.tab,"id":id,"at":"end"});
        self.host.request_then("winc/focus", params, |_, _| {});
    }

    /// Keeps the text of a field of an open database. Whether `id` was one.
    pub fn typed(&self, id: &str, value: &Value) -> bool {
        let mut shown = self.shown();
        let text = value.as_str().unwrap_or_default();
        if let Some(number) = id.strip_prefix("filter-") {
            if number == shown.filter_id.to_string() {
                shown.filter = text.to_owned();
            }
        } else if let Some(number) = id.strip_prefix("sql-") {
            if number == shown.sql_id.to_string() {
                shown.sql = text.to_owned();
            }
        } else {
            return false;
        }
        true
    }

    /// Stops the running statement without waiting for the server and drops the clicks and
    /// entered text up to event `last`.
    pub fn cancel(&self, last: u64) {
        self.skip.store(last.saturating_add(1), Ordering::Relaxed);
        if let Some(stop) = lock(&self.stop).clone() {
            thread::spawn(move || stop());
        }
    }

    pub fn cancelled(&self, number: u64) -> bool {
        number < self.skip.load(Ordering::Relaxed)
    }

    /// Marks the tab busy with event `number`, which runs a query if `running` is set.
    pub fn busy(self: &Arc<Self>, number: u64, running: bool) {
        let mut shown = self.shown();
        (shown.job, shown.running) = (Some(number), running);
        drop(shown);
        let link = self.clone();
        thread::spawn(move || {
            thread::sleep(BUSY_AFTER);
            let mut shown = link.shown();
            if shown.job != Some(number) {
                return;
            }
            shown.working = true;
            if shown.running {
                link.show_result(&shown);
            }
            let status = shown.status(&link, "");
            if shown.rendered {
                link.update("divider", shown.divider());
                link.update("status", status);
            } else {
                let nodes = json!([
                    shown.divider(),
                    {"type":"box","grow":true,"children":[]},
                    status,
                ]);
                link.send("winc/render", json!({"width":"wide","nodes":nodes}));
            }
        });
    }

    /// Ends an event that has not rendered the page.
    pub fn idle(&self) {
        let mut shown = self.shown();
        (shown.job, shown.running) = (None, false);
        if std::mem::take(&mut shown.working) {
            let status = shown.status(self, shown.note());
            self.update("divider", shown.divider());
            self.update("status", status);
        }
    }
}
