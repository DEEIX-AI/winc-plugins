//! 窗口中的变量面板。查询和单元格分别处理各自的内核消息。

use std::collections::HashMap;
use std::path::Path;

use indexmap::IndexMap;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::env::Env;
use crate::kernel::{Event, setup::literal};
use crate::lang::{thousands, tr, trf};
use crate::native::{NodeExt, boxed, button, text};
use crate::page::Page;
use crate::util;

const FILTER_THRESHOLD: usize = 12;
const MAX_OPEN: usize = 20;
/// 变量达到这个数量时按类别分区。
const SECTIONS_FROM: usize = 8;
const SECTIONS: [&str; 5] = ["scalars", "text", "containers", "arrays", "objects"];
/// 网格一页的行数和列数，与查询程序一致。
const ROWS: u64 = 12;
const COLS: u64 = 5;
const TREE: &str = "variables";

/// 使用内置的 exec，避免读取用户定义的同名函数。`targets` 是要读取内容的变量和各自的起始行列。
fn expression(targets: &Value, filter: Option<&str>) -> String {
    let source = literal(&include_str!("variables.py").replace("\r\n", "\n"));
    let query = filter.map_or_else(|| "None".to_owned(), literal);
    let labels = json!({"bits":tr("variables.bits")});
    format!(
        "(lambda b, ns: (b['exec']({source}, ns), ns['result'])[1])(
            (lambda:0).__builtins__, {{'namespace': (lambda:0).__globals__,
            'targets': {targets}, 'query': {query}, 'labels': {labels}, 'threshold': {FILTER_THRESHOLD}}})"
    )
}

/// 应答中名为 `name` 的表达式的值。IPython 给 ASCII JSON 加上单引号，并转义其中的反斜杠。
pub fn decode(reply: &Value, name: &str) -> Option<Value> {
    let item = &reply["user_expressions"][name];
    if reply["status"] != "ok" || item["status"] != "ok" {
        return None;
    }
    let raw = item["data"]["text/plain"].as_str()?;
    if raw.len() > 4 << 20 {
        return None;
    }
    let body = raw.strip_prefix('\'')?.strip_suffix('\'')?;
    serde_json::from_str(&body.replace("\\\\", "\\")).ok()
}

struct Probe {
    tab: u64,
    serial: u64,
    id: String,
    targets: Option<Vec<String>>,
    idle: bool,
    reply: Option<Value>,
}

/// 面板中的一个变量。
struct Row {
    /// `tree` 中的一项。
    item: Value,
    kind: usize,
    /// 展开后显示在这一行下面的节点。
    content: Vec<Value>,
    /// 网格的起始行、行数、起始列和列数。
    page: Option<[u64; 4]>,
}

impl Row {
    fn expandable(&self) -> bool {
        self.item["expandable"] == true
    }
}

#[derive(Default)]
pub struct Variables {
    panel: Option<u64>,
    visible: bool,
    notebook: Option<u64>,
    serial: Option<u64>,
    file: String,
    state: Option<&'static str>,
    probe: Option<Probe>,
    refresh: bool,
    redraw: bool,
    total: usize,
    more: usize,
    rows: IndexMap<String, Row>,
    /// 翻过页的变量的起始行和列。
    starts: HashMap<String, [u64; 2]>,
    filter: String,
    loaded_filter: String,
    open: Vec<String>,
    pending: Vec<String>,
}

impl Variables {
    pub fn follow(&mut self, tab: Option<u64>) {
        if self.notebook != tab {
            self.notebook = tab;
            self.serial = None;
            self.clear();
        }
    }

    pub fn closed(&mut self, tab: u64) {
        if self.notebook == Some(tab) {
            self.follow(None);
        }
    }

    fn clear(&mut self) {
        self.total = 0;
        self.rows.clear();
        self.filter.clear();
        self.loaded_filter.clear();
        self.more = 0;
        self.open.clear();
        self.starts.clear();
        self.pending.clear();
        self.redraw = true;
        self.refresh = true;
    }

    pub fn event(&mut self, method: &str, tab: u64, p: &Value) {
        if method == "winc/pageOpened" {
            self.panel = Some(tab);
            self.visible = false;
        } else if self.panel != Some(tab) {
            return;
        }
        match method {
            "winc/pageOpened" | "winc/pageResized" => {
                let visible = p
                    .get("width")
                    .is_none_or(|w| w.as_f64().is_some_and(|n| n > 0.0));
                if visible && !self.visible {
                    self.refresh = true;
                    self.redraw = true;
                }
                self.visible = visible;
            }
            "winc/pageClosed" => self.panel = None,
            "winc/input" if p["id"] == "filter" => {
                self.filter = util::clip(p["value"].as_str().unwrap_or_default(), 256);
                self.redraw = true;
                self.refresh = true;
            }
            "winc/change" if p["property"] == "expanded" => {
                let Some((name, _)) = self
                    .rows
                    .iter()
                    .find(|(_, row)| row.expandable() && row.item["id"] == p["item"])
                else {
                    return;
                };
                if p["value"] == true && !self.open.contains(name) {
                    self.open.push(name.clone());
                    if self.open.len() > MAX_OPEN {
                        self.open.remove(0);
                    }
                    self.pending.push(name.clone());
                } else if p["value"] == false {
                    self.open.retain(|n| n != name);
                }
                self.redraw = true;
                self.pending.retain(|n| self.open.contains(n));
            }
            "winc/click" => {
                let Some((id, step)) = p["id"].as_str().and_then(|id| id.rsplit_once('.')) else {
                    return;
                };
                let Some((name, [row, rows, col, cols])) = self
                    .rows
                    .iter()
                    .find(|(_, row)| row.item["id"] == id)
                    .and_then(|(name, row)| Some((name, row.page?)))
                else {
                    return;
                };
                let start = match step {
                    "up" => [row.saturating_sub(ROWS), col],
                    "down" if row + ROWS < rows => [row + ROWS, col],
                    "left" => [row, col.saturating_sub(COLS)],
                    "right" if col + COLS < cols => [row, col + COLS],
                    _ => return,
                };
                self.starts.insert(name.clone(), start);
                if !self.pending.contains(name) {
                    self.pending.push(name.clone());
                }
            }
            _ => {}
        }
    }

    /// 查询的应答和空闲通知可能以任意顺序到达。
    pub fn receive(&mut self, tab: u64, serial: u64, event: &Event) -> bool {
        let Some(probe) = &mut self.probe else {
            return false;
        };
        let msg = match event {
            Event::Shell(m) | Event::Iopub(m) | Event::Stdin(m) => m,
            _ => return false,
        };
        if tab != probe.tab || serial != probe.serial || msg.parent_id.as_ref() != Some(&probe.id) {
            return false;
        }
        match event {
            Event::Shell(_) => {
                probe.idle |= msg.content["status"] == "aborted";
                probe.reply = Some(decode(&msg.content, "variables").unwrap_or_default());
            }
            Event::Iopub(_)
                if msg.msg_type == "status" && msg.content["execution_state"] == "idle" =>
            {
                probe.idle = true;
            }
            _ => {}
        }
        if probe.idle
            && let Some(reply) = probe.reply.take()
        {
            let targets = probe.targets.take();
            self.probe = None;
            if self.notebook == Some(tab) && self.serial == Some(serial) && !self.refresh {
                self.accept(targets, reply);
            }
        }
        true
    }

    fn accept(&mut self, targets: Option<Vec<String>>, reply: Value) {
        self.redraw = true;
        let rows = reply["rows"].as_array();
        if let Some(names) = targets {
            for name in names {
                if !self.open.contains(&name) {
                    continue;
                }
                let Some(current) = self.rows.get_mut(&name) else {
                    continue;
                };
                if let Some(row) =
                    rows.and_then(|rs| rs.iter().take(MAX_OPEN).find(|r| r["name"] == name))
                {
                    *current = read(&name, row);
                    if !current.expandable() {
                        self.open.retain(|n| n != &name);
                    }
                } else {
                    current.content = vec![text(tr("variables.failed")).with("muted", true)];
                }
            }
            return;
        }
        let (Some(total), Some(rows)) = (reply["total"].as_u64(), rows) else {
            self.clear();
            self.refresh = false;
            self.state = Some("variables.failed");
            return;
        };
        let mut previous = std::mem::take(&mut self.rows);
        for row in rows.iter().take(500) {
            if let Some(name) = row["name"].as_str()
                && util::chars(name) <= 256
            {
                let name = name.to_owned();
                let mut next = read(&name, row);
                // 刷新途中展开或翻页的行沿用旧内容，等单独查询完成。
                if next.expandable()
                    && self.pending.contains(&name)
                    && let Some(old) = previous.get_mut(&name)
                {
                    next.content = std::mem::take(&mut old.content);
                    next.page = old.page;
                }
                self.rows.insert(name, next);
            }
        }
        self.total = (total as usize).max(self.rows.len());
        self.more =
            (reply["matched"].as_u64().unwrap_or(total) as usize).saturating_sub(self.rows.len());
        if self.total <= FILTER_THRESHOLD {
            self.filter.clear();
        }
        self.loaded_filter.clone_from(&self.filter);
        self.open.retain(|name| match self.rows.get(name) {
            Some(row) => row.expandable(),
            None => !self.filter.is_empty() || self.more > 0,
        });
        self.pending
            .retain(|n| self.open.contains(n) && self.rows.contains_key(n));
        self.state = (self.total == 0).then_some("variables.empty");
    }

    /// 单元格优先。队列未结束时只记下刷新请求。
    pub fn pump(&mut self, env: &Env, pages: &mut HashMap<u64, Page>) {
        if self.probe.as_ref().is_some_and(|probe| {
            pages.get(&probe.tab).is_none_or(|p| {
                p.kernel_serial != probe.serial
                    || p.session.kernel.as_ref().is_none_or(|k| k.is_locked())
            })
        }) {
            self.probe = None;
        }
        let Some(panel) = self.panel.filter(|_| self.visible) else {
            return;
        };
        let page = self.notebook.and_then(|t| pages.get_mut(&t));
        let file = page
            .as_ref()
            .and_then(|p| {
                let loc = &p.location;
                let path = loc
                    .path
                    .as_deref()
                    .or_else(|| loc.remote.as_ref()?["path"].as_str())?;
                Path::new(path).file_name()?.to_str()
            })
            .unwrap_or_default();
        if file != self.file {
            self.file = file.to_owned();
            self.redraw = true;
        }
        match page {
            None => self.unavailable("variables.none"),
            Some(page) => self.sync(page),
        }
        if self.redraw {
            self.redraw = false;
            env.send(
                "winc/render",
                json!({"page":"variables", "tab":panel, "nodes":self.nodes()}),
            );
        }
    }

    fn unavailable(&mut self, state: &'static str) {
        if self.state != Some(state) || self.serial.is_some() {
            self.clear();
            self.serial = None;
            self.state = Some(state);
        }
    }

    fn sync(&mut self, page: &mut Page) {
        let language = page
            .specs
            .get(&page.kernel)
            .map_or(&page.language, |s| &s.language);
        if !language.eq_ignore_ascii_case("python") {
            self.unavailable("variables.other");
            return;
        }
        let Some(kernel) = page
            .session
            .kernel
            .as_mut()
            .filter(|k| !k.is_locked() && !page.preparing && page.state != "dead")
        else {
            self.unavailable("variables.off");
            return;
        };
        if self.serial != Some(page.kernel_serial) {
            self.clear();
            self.serial = Some(page.kernel_serial);
            self.state = None;
        }
        self.refresh |= page.queue.is_some();
        if self.probe.is_some()
            || !page.jobs.is_empty()
            || page.queue.is_some()
            || page.question.is_some()
            || page.state != "idle"
            || kernel.status != "idle"
        {
            return;
        }
        let targets = if self.refresh {
            self.refresh = false;
            self.pending.clear();
            None
        } else if !self.pending.is_empty() {
            Some(std::mem::take(&mut self.pending))
        } else {
            return;
        };
        let starts = |names: &[String]| {
            let start = |n| self.starts.get(n).copied().unwrap_or_default();
            names.iter().map(|n| (n.clone(), json!(start(n)))).collect()
        };
        let code = match &targets {
            Some(names) => expression(&Value::Object(starts(names)), None),
            None => expression(&Value::Object(starts(&self.open)), Some(&self.filter)),
        };
        match kernel.probe(&code) {
            Ok(id) => {
                self.probe = Some(Probe {
                    tab: page.tab,
                    serial: page.kernel_serial,
                    id,
                    targets,
                    idle: false,
                    reply: None,
                })
            }
            Err(_) => self.accept(targets, Value::Null),
        }
    }

    fn nodes(&mut self) -> Vec<Value> {
        let local = self.filter != self.loaded_filter;
        let needle = fold(&self.filter);
        let mut shown: Vec<(&String, &mut Row)> = self
            .rows
            .iter_mut()
            .filter(|(name, _)| !local || needle.is_empty() || fold(name).contains(&needle))
            .collect();
        let sections = self.total >= SECTIONS_FROM;
        if sections {
            shown.sort_by_key(|(_, row)| row.kind);
        }
        // 展开的内容放在两段 `tree` 之间。
        let mut groups = Vec::new();
        let mut list = Vec::new();
        let mut items = Vec::new();
        let mut trees = 0;
        let mut close = |items: &mut Vec<Value>, list: &mut Vec<Value>| {
            if !items.is_empty() {
                let id = if trees == 0 {
                    TREE.to_owned()
                } else {
                    format!("{TREE}.{trees}")
                };
                trees += 1;
                list.push(json!({"type":"tree", "id":id, "items":std::mem::take(items)}));
            }
        };
        let mut section = None;
        for (name, row) in shown {
            if sections && section != Some(row.kind) {
                section = Some(row.kind);
                close(&mut items, &mut list);
                groups.push(std::mem::take(&mut list));
                list.push(heading(row.kind));
            }
            if row.expandable() {
                let open = self.open.contains(name);
                row.item.set("expanded", open);
                items.push(row.item.clone());
                if !open {
                    row.content.clear();
                } else if !row.content.is_empty() {
                    close(&mut items, &mut list);
                    list.push(boxed(row.content.clone()));
                }
            } else {
                items.push(row.item.clone());
            }
        }
        if !local && self.more > 0 {
            let more = trf("variables.more", &[("count", &thousands(self.more))]);
            items.push(json!({"id":"more","text":more}));
        }
        close(&mut items, &mut list);
        groups.push(list);
        groups.retain(|group| !group.is_empty());
        // 上次查全且只缩小筛选范围时，可以直接判定没有匹配项。
        let mut state = self.state;
        if self.total > 0
            && groups.is_empty()
            && (!local || (self.more == 0 && needle.contains(&fold(&self.loaded_filter))))
        {
            state = Some("variables.noMatches");
        }
        let mut nodes = Vec::new();
        if !self.file.is_empty() {
            let mut title = clean(&self.file, 256);
            if state.is_none() && self.total > 0 {
                title.push_str(" · ");
                title.push_str(&thousands(self.total));
            }
            nodes.push(text(&title).with("muted", true));
        }
        if self.total > FILTER_THRESHOLD {
            nodes.push(json!({"type":"input","id":"filter","placeholder":tr("variables.filter"),"value":self.filter}));
        }
        if !nodes.is_empty() {
            nodes.push(json!({"type": "separator"}));
        }
        nodes.extend((groups.into_iter()).map(|group| boxed(group).with("gap", 0)));
        if let Some(state) = state {
            nodes.push(text(tr(state)).with("muted", true));
        }
        nodes
    }
}

/// 统一大小写，保留无点的 ı，兼容 ß 和 ss 等多字符匹配。
fn fold(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        if c == 'ı' {
            out.push(c);
        } else {
            out.extend(c.to_uppercase());
        }
    }
    out
}

fn heading(kind: usize) -> Value {
    let name = tr([
        "variables.scalars",
        "variables.text",
        "variables.containers",
        "variables.arrays",
        "variables.objects",
    ][kind]);
    json!({"type":"text", "muted":true, "spans":[{"text":name, "bold":true}]})
}

fn read(name: &str, row: &Value) -> Row {
    let id = format!("var.{}", util::hex(&Sha256::digest(name)));
    let kind = SECTIONS.iter().position(|kind| row["kind"] == *kind);
    let mut item = json!({
        "id":id, "text":clean(name, 256),
        "detail":clean(row["detail"].as_str().unwrap_or_default(), 288)
    });
    if row["expandable"] == true {
        item.set("expandable", true);
    }
    let view = &row["view"];
    let page = serde_json::from_value(view["page"].clone()).ok();
    Row {
        content: if view.is_object() {
            content(&id, view, page)
        } else {
            Vec::new()
        },
        item,
        kind: kind.unwrap_or(SECTIONS.len() - 1),
        page,
    }
}

/// 一个变量的内容，后面是它的范围和翻页按钮。
fn content(id: &str, view: &Value, page: Option<[u64; 4]>) -> Vec<Value> {
    let mut nodes = Vec::new();
    let mut shown = 0;
    if let Some(source) = view["text"].as_str() {
        shown = util::chars(source);
        nodes.push(json!({"type":"code", "language":"text", "text":source}));
    } else if let Some(body) = view["body"].as_array() {
        shown = body.len();
        let right = |c: usize| view["right"][c] == true;
        let cell = |c: usize, value: &Value| {
            let align = if c > 0 && right(c - 1) {
                "right"
            } else {
                "left"
            };
            json!({"text":clean(value.as_str().unwrap_or_default(), 96), "align":align, "header":c == 0})
        };
        let body: Vec<Vec<Value>> = body
            .iter()
            .filter_map(Value::as_array)
            .map(|cells| {
                cells
                    .iter()
                    .enumerate()
                    .map(|(c, value)| cell(c, value))
                    .collect()
            })
            .collect();
        let mut table = json!({"type":"table", "body":body});
        if let Some(head) = view["head"].as_array().filter(|head| !head.is_empty()) {
            let title = |at: usize| {
                std::iter::once(json!(""))
                    .chain(
                        head.iter()
                            .enumerate()
                            .map(|(c, column)| cell(c + 1, &column[at])),
                    )
                    .collect::<Vec<_>>()
            };
            let mut rows = vec![title(0)];
            if head.iter().any(|column| column[1] != "") {
                rows.push(title(1));
            }
            table.set("head", rows);
        }
        nodes.push(table);
    }
    let Some([row, rows, col, cols]) = page else {
        let count = view["count"].as_u64().unwrap_or(0) as usize;
        if count > shown {
            let range = range(0, shown as u64, count as u64);
            nodes.push(text(&range).with("muted", true));
        }
        return nodes;
    };
    let mut bar = Vec::new();
    let mut ranges = Vec::new();
    for ([back, next], start, size, total) in [
        (["up", "down"], row, ROWS, rows),
        (["left", "right"], col, COLS, cols),
    ] {
        if total > size {
            bar.push(step(id, back, start == 0));
            bar.push(step(id, next, start + size >= total));
            ranges.push(range(start, (start + size).min(total), total));
        }
    }
    if !bar.is_empty() {
        bar.push(text(&ranges.join(" · ")).with("muted", true));
        nodes.push(boxed(bar).with("direction", "row").with("gap", 4));
    }
    nodes
}

/// 显示的范围和总数。
fn range(start: u64, end: u64, total: u64) -> String {
    let [first, last, total] = [start + 1, end, total].map(|n| thousands(n as usize));
    if first == last {
        format!("{last} / {total}")
    } else {
        format!("{first}–{last} / {total}")
    }
}

fn step(id: &str, step: &str, disabled: bool) -> Value {
    let (title, icon) = match step {
        "up" => ("variables.up", "icons/up.svg"),
        "down" => ("variables.down", "icons/down.svg"),
        "left" => ("variables.left", "icons/left.svg"),
        _ => ("variables.right", "icons/right.svg"),
    };
    button(&format!("{id}.{step}"), tr(title))
        .with("icon", icon)
        .with("compact", true)
        .with("tooltip", tr(title))
        .with("disabled", disabled)
}

fn clean(s: &str, max: usize) -> String {
    util::head(s, max).chars().map(|c| {
        if c.is_control() || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            ' '
        } else {
            c
        }
    }).collect()
}
