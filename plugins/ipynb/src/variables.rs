//! 窗口中的变量面板。查询和单元格分别处理各自的内核消息。

use std::collections::HashMap;
use std::path::Path;

use indexmap::IndexMap;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::env::Env;
use crate::kernel::{Event, setup::literal};
use crate::lang::{thousands, tr, trf};
use crate::native::{NodeExt, text};
use crate::page::Page;
use crate::util;

const FILTER_THRESHOLD: usize = 12;
const MAX_OPEN: usize = 20;
const TREE: &str = "variables";

/// 使用内置的 exec，避免读取用户定义的同名函数。
fn expression(names: &[String], filter: Option<&str>) -> String {
    let source = literal(include_str!("variables.py"));
    let names = json!(names);
    let query = filter.map_or_else(|| "None".to_owned(), literal);
    let labels = json!({
        "bits":tr("variables.bits"), "memory":tr("variables.memory"), "more":tr("variables.more")
    });
    format!(
        "(lambda b, ns: (b['exec']({source}, ns), ns['result'])[1])(
            (lambda:0).__builtins__, {{'namespace': (lambda:0).__globals__,
            'targets': {names}, 'query': {query}, 'labels': {labels}, 'threshold': {FILTER_THRESHOLD}}})"
    )
}

/// IPython 给 ASCII JSON 加上单引号，并转义其中的反斜杠。
fn decode(reply: &Value) -> Option<Value> {
    let item = &reply["user_expressions"]["variables"];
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
    rows: IndexMap<String, Value>,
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
            "winc/change" if p["id"] == TREE && p["property"] == "expanded" => {
                let Some((name, _)) = self
                    .rows
                    .iter()
                    .find(|(_, row)| row["expandable"] == true && row["id"] == p["item"])
                else {
                    return;
                };
                if p["value"] == true && !self.open.contains(name) {
                    self.open.push(name.clone());
                    if self.open.len() > MAX_OPEN {
                        self.open.remove(0);
                        self.redraw = true;
                    }
                    self.pending.push(name.clone());
                } else if p["value"] == false {
                    self.open.retain(|n| n != name);
                }
                self.pending.retain(|n| self.open.contains(n));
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
                probe.reply = Some(decode(&msg.content).unwrap_or_default());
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
                    *current = item(&name, row, true);
                    if row["expandable"] != true {
                        self.open.retain(|n| n != &name);
                    }
                } else {
                    let id = current["id"].as_str().unwrap_or_default();
                    current["items"] =
                        json!([{"id":format!("child.{id}.0"), "text":tr("variables.failed")}]);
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
                let mut next = item(&name, row, self.open.contains(&name));
                // 刷新途中展开的行沿用旧子项，等单独查询完成。
                if next["expandable"] == true
                    && self.pending.contains(&name)
                    && let Some(old) = previous.get_mut(&name)
                {
                    next["items"] = old["items"].take();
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
            Some(row) => row["expandable"] == true,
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
        let code = match &targets {
            Some(names) => expression(names, None),
            None => expression(&self.open, Some(&self.filter)),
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
        let mut items = Vec::new();
        let local = self.filter != self.loaded_filter;
        let needle = fold(&self.filter);
        for (name, row) in &mut self.rows {
            if local && !needle.is_empty() && !fold(name).contains(&needle) {
                continue;
            }
            if row["expandable"] == true {
                let open = self.open.contains(name);
                row.set("expanded", open);
                if !open && let Some(children) = row.get_mut("items") {
                    children.take();
                }
            }
            items.push(row.clone());
        }
        // 上次查全且只缩小筛选范围时，可以直接判定没有匹配项。
        let mut state = self.state;
        if self.total > 0
            && items.is_empty()
            && (!local || (self.more == 0 && needle.contains(&fold(&self.loaded_filter))))
        {
            state = Some("variables.noMatches");
        }
        if !local && self.more > 0 {
            let more = trf("variables.more", &[("count", &thousands(self.more))]);
            items.push(json!({"id":"more","text":more}));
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
        if !items.is_empty() || state.is_none() {
            nodes.push(json!({"type":"tree","id":TREE,"items":items}));
        }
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

fn item(name: &str, row: &Value, open: bool) -> Value {
    let id = util::hex(&Sha256::digest(name));
    let mut item = json!({
        "id":format!("var.{id}"), "text":clean(name, 256),
        "detail":clean(row["detail"].as_str().unwrap_or_default(), 288)
    });
    if row["expandable"] == true {
        item.set("expandable", true);
        if open && let Some(children) = row["children"].as_array() {
            let items = children
                .iter()
                .take(51)
                .enumerate()
                .map(|(i, child)| {
                    json!({
                        "id":format!("child.{id}.{i}"),
                        "text":clean(child[0].as_str().unwrap_or_default(), 96),
                        "detail":clean(child[1].as_str().unwrap_or_default(), 96)
                    })
                })
                .collect::<Vec<_>>();
            item.set("items", items);
        }
    }
    item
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
