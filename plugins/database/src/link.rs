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
    /// The width and height of the page, rounded up.
    size: (u64, u64),
    /// The name of the open database.
    pub title: String,
    /// Whether a query is running.
    pub running: bool,
    /// The result of the last query and the line below it.
    pub result: Vec<Value>,
    pub note: String,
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

/// A square button with only an icon.
pub fn icon(id: &str, icon: &str, text: &str) -> Value {
    json!({"type":"button","id":id,"icon":icon,"compact":true,"text":text,"tooltip":text})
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

/// Shows `text` as an error outside the page.
pub fn alarm(host: &Host, text: &str) {
    host.notify("winc/notify", json!({"message":text,"level":"error"}));
}

impl Shown {
    /// The box that says that the tab is busy, or else shows `note`.
    pub fn status(&self, link: &Link, note: &str) -> Value {
        let children = if self.working && lock(&link.stop).is_some() {
            let text = link.host.tr("cancel");
            json!([{"type":"button","id":"cancel","icon":"winc:stop","text":text}])
        } else if self.working {
            json!([beside(link.host.tr("busy"))])
        } else if note.is_empty() {
            json!([])
        } else {
            json!([beside(note)])
        };
        json!({"type":"box","id":"status","children":children})
    }

    /// The color of a field as a background that covers the page.
    fn shade(&self) -> Value {
        let source = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\" \
                      preserveAspectRatio=\"none\"><rect width=\"1\" height=\"1\" \
                      fill=\"currentColor\" fill-opacity=\".05\"/></svg>";
        json!({"type":"svg","source":source,"width":self.size.0,"height":self.size.1,"alt":""})
    }

    fn note(&self) -> &str {
        match (self.view, &self.data) {
            (DATA, Some(data)) => &data.note,
            _ => "",
        }
    }

    /// The controls, the region and the bottom line of the open view.
    fn content(&self, link: &Link) -> Value {
        let tr = |key| link.host.tr(key);
        let region = |id: &str, body: &[Value]| json!({"type":"box","id":id,"grow":true,"gap":12,"children":body});
        let none = Data::default();
        let mut children = Vec::new();
        let mut pager: &[Value] = &[];
        match self.view {
            DATA => {
                let data = self.data.as_ref().unwrap_or(&none);
                let field = json!({"type":"input","id":format!("filter-{}", self.filter_id),
                    "placeholder":tr("filter"),"tooltip":tr("filter.tip"),"value":self.filter,
                    "disabled":data.unsearchable});
                children.push(row(
                    0,
                    json!([
                        column(2, json!([column(0, json!([])), field])),
                        space(1, BUTTON),
                    ]),
                ));
                let id = format!("rows-{}", data.region);
                children.push(region(&id, &data.body));
                pager = &data.pager;
            }
            QUERY => {
                children.push(row(
                    8,
                    json!([
                        {"type":"button","id":"run","icon":"winc:run","text":tr("run"),
                            "tooltip":"Shift+Enter","primary":true},
                        icon("load", "winc:file-code", tr("load")),
                    ]),
                ));
                let field = json!({"type":"code","id":format!("sql-{}", self.sql_id),
                    "language":"sql","editable":true,"text":self.sql});
                let mut editor = region("below", &[field]);
                editor["click"] = true.into();
                editor["backdrop"] = self.shade();
                children.push(editor);
            }
            _ => {
                let body = self.structure.as_deref().unwrap_or_default();
                children.push(region("structure", body));
            }
        }
        let mut line = vec![row(
            0,
            json!([self.status(link, self.note()), space(1, BUTTON)]),
        )];
        line.extend_from_slice(pager);
        children.push(row(8, json!(line)));
        json!({"type":"box","grow":true,"gap":12,"children":children})
    }

    /// The whole page of an open database.
    fn page(&self, link: &Link) -> Value {
        let mut head = self.head.clone();
        if let (DATA, Some(data)) = (self.view, &self.data)
            && !head.is_empty()
        {
            head.splice(1..1, data.sort.clone());
        }
        let tabs = json!({"type":"tabs","id":"view","selected":self.view,
            "titles":TABS.map(|k| link.host.tr(k)),
            "children":TABS.map(|_| column(0, json!([])))});
        json!({"type":"box","id":"all","grow":true,"gap":12,"children":[
            row(8, json!(head)),
            {"type":"box","grow":true,"gap":12,"children":[tabs, self.content(link)]},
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

    /// Keeps the size of the page from an event.
    pub fn resized(&self, p: &Value) {
        let mut shown = self.shown();
        let side = |key: &str, last: u64| {
            p[key]
                .as_f64()
                .map_or(last, |side| (side as u64 / 200 + 1) * 200)
        };
        let size = (side("width", shown.size.0), side("height", shown.size.1));
        if std::mem::replace(&mut shown.size, size) != size && shown.view == QUERY && shown.rendered
        {
            self.update("all", shown.page(self));
        }
    }

    /// Forgets everything shown except the size of the page.
    pub fn reset(&self) {
        let mut shown = self.shown();
        *shown = Shown {
            size: shown.size,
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
                link.update("status", status);
            } else {
                let nodes = json!([{"type":"box","grow":true,"children":[]}, status]);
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
            self.update("status", status);
        }
    }
}
