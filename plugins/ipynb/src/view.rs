//! 构建视图中页面的节点。内核的消息只替换发生变化的输出区域。

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};

use serde_json::{Map, Value, json};

use crate::ansi::stream_suffix;
use crate::cell::KINDS;
use crate::env::Env;
use crate::lang::{thousands, tr, trf};
use crate::measure;
use crate::measure::Metrics;
use crate::native::{Limit, Native, NodeExt, Res, align, boxed, button, size, text};
use crate::nodes::{Node, Span, Text};
use crate::outputs::{LOADER_MIMES, RenderContext, render_markdown_cell, render_output};
use crate::page::{Page, Removed};
use crate::util::{self, clip};

/// 放不下整个文档时，每次至少增加的单元格数。
const BATCH: usize = 64;
/// 单元格一次显示的输出数。
const GROUP: usize = 50;
/// 左侧一列的宽度和图标点击区域的边长（逻辑像素）。
const GUTTER: i64 = 28;
/// 右侧一列的宽度（逻辑像素），与纯图标动作菜单及输出展开按钮同宽。
const SIDE: i64 = GUTTER;
/// 没有数字时编号一栏的高度（逻辑像素）。
const NUMBER: i64 = 16;
/// 编号与用时两行的高度。
const TIMED: i64 = 28;
/// 一行中相邻部分的间距（逻辑像素）。
const GAP: i64 = 8;
/// 输出两侧的两列与三列之间的空隙之和（逻辑像素）。
const MARGINS: i64 = GUTTER + SIDE + 2 * GAP;
/// 页面内容一栏在第一次绘制之前和之后的最大宽度（逻辑像素）。
const UNDRAWN: f64 = 720.0;
const WIDE: f64 = 1200.0;
/// 输出区域不经展开的最大高度和展开后的最大高度（逻辑像素）。
const REGION: i64 = 400;
const TALL: i64 = 2400;
/// 有一项内容的输出行的节点数。没有内容的输出行只有两个节点。
const OUTPUT: usize = 5;
/// 不是 Python 代码的行的开头：魔法命令、外壳命令和帮助。
const SKIP: [&str; 3] = ["%", "!", "?"];
/// 魔法命令之后仍是内核中 Python 代码的单元格魔法。
const PYTHON_MAGICS: [&str; 4] = ["capture", "prun", "time", "timeit"];
/// 在 notebook 中不算问题的诊断：单元格之间的空行和导入位置、屏蔽行留下的空格、末尾的分号、
/// 直接写出的表达式和顶层的 `await`。
const NOTEBOOK_CODES: [&str; 10] = [
    "B018",
    "E302",
    "E305",
    "E402",
    "E703",
    "F704",
    "PLE1142",
    "W292",
    "W293",
    "reportUnusedExpression",
];
/// 名字未定义的诊断。
const UNDEFINED_CODES: [&str; 3] = ["F821", "reportUndefinedVariable", "unresolved-reference"];
/// 文字流的输出区域可取的高度（逻辑像素）。
const STEPS: [i64; 7] = [32, 64, 96, 144, 208, 288, REGION];

fn icon(action: &str) -> &'static str {
    match action {
        "add" | "addMarkdown" => "winc:add",
        "undo" => "winc:history",
        "prevPage" => "icons/up.svg",
        "nextPage" => "icons/down.svg",
        _ => "",
    }
}

/// 只显示图标的按钮，名称作为提示。
fn icon_button(id: &str, action: &str) -> Value {
    button(id, tr(action))
        .with("icon", icon(action))
        .with("compact", true)
        .with("subtle", true)
        .with("tooltip", tr(action))
}

pub fn drawing(width: i64, height: i64, body: &str) -> Value {
    let source = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">{body}</svg>"#
    );
    json!({"type": "svg", "width": width, "height": height, "source": source})
}

/// 不超过一般最大高度的区域高度。
fn rounded(need: f64) -> i64 {
    ((need.ceil() as i64 + 7) / 8 * 8).clamp(STEPS[0], REGION)
}

fn is_error(output: Option<&Value>) -> bool {
    output.is_some_and(|o| o["output_type"] == "error")
}

/// 占住一列的空白。
fn blank(width: i64) -> Value {
    drawing(width, 1, "")
}

/// 视图中的单元格，按文档顺序。
#[derive(Default)]
pub struct Visible {
    order: Vec<String>,
    set: HashSet<String>,
}

impl Visible {
    pub fn contains(&self, key: &str) -> bool {
        self.set.contains(key)
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &String> {
        self.order.iter()
    }

    pub fn push(&mut self, key: String) {
        self.set.insert(key.clone());
        self.order.push(key);
    }

    pub fn pop(&mut self) -> Option<String> {
        let key = self.order.pop()?;
        self.set.remove(&key);
        Some(key)
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.set.clear();
    }

    pub fn keys(&self) -> &HashSet<String> {
        &self.set
    }
}

fn is_bad_source(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{7f}'..='\u{9f}')
}

/// 统计树中的节点、控件、输入框、编辑器和显示的字符数。
pub fn usage(nodes: &[Value]) -> (usize, usize, usize, usize, usize) {
    let (mut count, mut controls, mut inputs, mut editors, mut chars) = (0, 0, 0, 0, 0);
    let mut stack: Vec<&Value> = nodes.iter().collect();
    while let Some(node) = stack.pop() {
        count += 1;
        let kind = node["type"].as_str().unwrap_or_default();
        if let Some(children) = node["children"].as_array() {
            stack.extend(children);
        }
        if kind == "code" && util::truthy(&node["editable"]) {
            editors += 1;
            controls += 1;
        } else if kind == "input" {
            inputs += 1;
            controls += 1;
        } else if util::truthy(&node["activate"])
            || matches!(
                kind,
                "button" | "select" | "checkbox" | "slider" | "play" | "tabs" | "animation"
            )
        {
            controls += 1;
        }
        if matches!(kind, "table" | "animation" | "image" | "svg") {
            chars += characters(node);
            continue;
        }
        for field in ["text", "source", "label", "tooltip", "placeholder", "latex"] {
            chars += node[field].as_str().map_or(0, util::chars);
        }
        for field in ["options", "titles"] {
            chars += node[field].as_array().map_or(0, |a| {
                a.iter().map(|s| s.as_str().map_or(0, util::chars)).sum()
            });
        }
        for span in node["spans"].as_array().into_iter().flatten() {
            chars += match span {
                Value::String(s) => util::chars(s),
                other => other["text"].as_str().map_or(0, util::chars),
            };
        }
    }
    (count, controls, inputs, editors, chars)
}

/// 树中所有文本值的字符。
pub fn characters(value: &Value) -> usize {
    match value {
        Value::Array(items) => items.iter().map(characters).sum(),
        Value::Object(map) => map.values().map(characters).sum(),
        Value::String(s) => util::chars(s),
        _ => 0,
    }
}

pub fn row(children: Vec<Value>) -> Value {
    boxed(children).with("direction", "row").with("gap", 8)
}

pub fn editor_source(source: &str) -> String {
    source.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn editable(kind: &str, source: &str) -> bool {
    KINDS.contains(&kind)
        && util::chars(&editor_source(source)) <= 100_000
        && !source.chars().any(is_bad_source)
}

/// 整个单元格是否交给魔法命令处理，而不是由内核当作 Python 代码运行。
fn is_magic(source: &str) -> bool {
    source.trim_start().strip_prefix("%%").is_some_and(|rest| {
        let name = rest.split_whitespace().next().unwrap_or_default();
        !PYTHON_MAGICS.contains(&name)
    })
}

impl Page {
    pub fn view_close(&mut self, env: &mut Env) {
        for native in self.native.values_mut() {
            native.dispose(&mut env.images);
        }
        self.native.clear();
        self.tails.clear();
    }

    pub fn update(&self, env: &Env, name: &str, node: Value) {
        self.send(env, "winc/update", json!({"id": name, "node": node}));
    }

    /// 告知 Winc 文档版本以及哪些控件用来编辑它。
    pub fn dirty(&self, env: &Env, controls: bool) {
        let mut params = json!({"version": self.version,
            "dirty": self.book().dirty() || !self.session.running.is_empty()});
        if controls {
            let mut edits: Vec<String> = ["add", "addMarkdown", "undo", "clear-all"]
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
            for (name, (action, _)) in &self.actions {
                if ["src", "menu", "confirm", "after", "afterMarkdown"].contains(&action.as_str()) {
                    edits.push(name.clone());
                }
            }
            params["edits"] = json!(edits);
        }
        self.send(env, "winc/setDirty", params);
    }

    pub fn end(&self) -> usize {
        self.start + self.visible.len()
    }

    fn navigation_node(&self) -> Value {
        let total = self.book().cells.len();
        let range = trf(
            "range",
            &[
                ("first", &total.min(self.start + 1).to_string()),
                ("last", &self.end().to_string()),
                ("total", &total.to_string()),
            ],
        );
        row(vec![
            icon_button("prevPage", "prevPage").with("disabled", self.start == 0),
            button("jump", &range)
                .with("subtle", true)
                .with("tooltip", tr("jump")),
            icon_button("nextPage", "nextPage").with("disabled", self.end() >= total),
        ])
        .with("id", "nav")
    }

    /// 单元格之间的悬停插入条：静止时完全隐藏为自然留白，指针移入时显现「+ 代码 / + Markdown」。
    fn insert_divider(&mut self, key: &str) -> Value {
        let code_id = self.bind(key, "insCode", "after");
        let md_id = self.bind(key, "insMd", "afterMarkdown");
        let strip = boxed(vec![
            boxed(Vec::new()),
            button(&code_id, tr("add"))
                .with("icon", "winc:add")
                .with("subtle", true)
                .with("tooltip", tr("after")),
            button(&md_id, tr("addMarkdown"))
                .with("icon", "winc:add")
                .with("subtle", true)
                .with("tooltip", tr("afterMarkdown")),
            boxed(Vec::new()),
        ])
        .with("direction", "row")
        .with("gap", 6)
        .with("reveal", "hover");
        row(vec![blank(GUTTER), strip, blank(SIDE)])
    }

    fn cells_box(&self, nodes: Vec<Value>, with_inserts: bool) -> Value {
        let body = if nodes.is_empty() {
            vec![boxed(vec![text(tr("emptyNotebook")).with("muted", true)]).with("center", true)]
        } else {
            nodes
        };
        let gap = if with_inserts { 4 } else { 14 };
        boxed(body).with("id", "cells").with("gap", gap)
    }

    fn roots(&self, nodes: Vec<Value>, with_inserts: bool) -> Vec<Value> {
        let mut roots = Vec::new();
        if self.start > 0 || self.end() < self.book().cells.len() {
            roots.push(self.navigation_node());
        }
        roots.push(self.cells_box(nodes, with_inserts));
        roots.push(self.footer());
        roots
    }

    /// 最后一个单元格下方的一行轻量操作按钮。
    pub fn footer(&self) -> Value {
        let mut nodes = vec![blank(GUTTER)];
        let mut add = |name: &str, title: &str| {
            nodes.push(
                button(name, tr(title))
                    .with("icon", icon(title))
                    .with("subtle", true),
            );
        };
        if self.end() < self.book().cells.len() {
            add("nextPageEnd", "nextPage");
        } else {
            add("add", "add");
            add("addMarkdown", "addMarkdown");
        }
        match self.removed.last() {
            Some(Removed::Cell(..)) => add("undo", "undoDelete"),
            Some(Removed::Outputs(_)) => add("undo", "undoClear"),
            None => {}
        }
        row(nodes).with("id", "footer")
    }

    fn editor_limit(&self, env: &Env) -> usize {
        env.caps
            .limits
            .code_inputs
            .unwrap_or(env.caps.limits.inputs)
    }

    /// 代码编辑器没有单独限额时，两种输入共用同一份配额。
    fn input_count(&self, env: &Env, fields: usize, editors: usize) -> usize {
        if env.caps.limits.code_inputs.is_some() {
            fields
        } else {
            fields + editors
        }
    }

    fn fits(&mut self, env: &Env, roots: &[Value]) -> bool {
        let limits = env.caps.limits;
        let (mut count, controls, fields, editors, chars) = usage(roots);
        let inputs = self.input_count(env, fields, editors);
        // 为没有输出的代码单元格和撤销按钮预留节点。
        count += self
            .sizes
            .values()
            .map(|n| OUTPUT.saturating_sub(*n))
            .sum::<usize>();
        count += usize::from(self.removed.is_empty());
        if count > limits.nodes
            || controls > limits.controls
            || editors > self.editor_limit(env)
            || inputs > limits.inputs
            || chars > limits.page_text
        {
            return false;
        }
        let params = json!({"page": "notebook", "tab": self.tab, "width": "wide", "nodes": roots});
        let message = json!({"jsonrpc": "2.0", "method": "winc/render", "params": params});
        if size(&message) > limits.message {
            return false;
        }
        self.usage = (count, controls, inputs, chars);
        self.editors = editors;
        true
    }

    /// 先按每个单元格至少需要的资源，排除放不进一页的文档。
    fn can_show_all(&self, env: &Env) -> bool {
        let cells = &self.book().cells;
        let limits = env.caps.limits;
        let per_cell = if cells.len() <= BATCH { 5 } else { 3 };
        if cells.len() * per_cell > limits.controls {
            return false;
        }
        let separate = limits.code_inputs.is_some();
        // 每个单元格至少有六个节点：外框、一行、图标、正文、菜单和一处空白。代码单元格还有正文一列、
        // 输出行、编号和输出区域。输出行有了内容时再加上内容和右侧空白。
        let mut nodes = 6 * cells.len();
        if separate && nodes > limits.nodes {
            return false;
        }
        let (mut editors, mut chars) = (0, 0);
        for cell in cells {
            if separate && cell.kind == "code" {
                nodes += 1 + OUTPUT;
                if nodes > limits.nodes {
                    return false;
                }
            }
            if cell.kind == "markdown" && !self.editing.contains(&cell.key) {
                continue;
            }
            if editable(&cell.kind, &cell.source) {
                editors += 1;
                if editors > self.editor_limit(env) {
                    return false;
                }
                if separate {
                    chars += util::chars(&editor_source(&cell.source));
                    if chars > limits.page_text {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// 显示整个文档，放不下一页时显示其中的一页。
    pub fn show(
        &mut self,
        env: &mut Env,
        start: usize,
        initial: bool,
        backwards: bool,
        focus: Option<usize>,
    ) -> Res<()> {
        let total = self.book().cells.len();
        self.selected = focus
            .and_then(|f| self.book().cells.get(f))
            .map(|c| c.key.clone());
        let mut full = self.can_show_all(env);
        let mut batch = BATCH;
        if start == self.start && !backwards {
            batch = batch.max(self.visible.len());
        }
        let mut length = if full { total } else { total.min(batch) };
        let (roots, nodes_len, nodes, hover_inserts) = loop {
            self.view_close(env);
            self.actions.clear();
            self.menus.clear();
            self.documents.clear();
            self.visible.clear();
            self.sizes.clear();
            if full {
                self.start = 0;
            } else if backwards {
                self.start = start.saturating_sub(length);
            } else {
                // 末尾的一页也显示满。
                self.start = start.min(total.saturating_sub(length));
                if let Some(f) = focus {
                    if f < self.start {
                        self.start = f;
                    } else if f >= self.start + length {
                        self.start = f + 1 - length;
                    }
                }
            }
            if focus.is_none() && total > 0 {
                self.selected = Some(self.book().cells[self.start].key.clone());
            }
            let mut nodes = Vec::new();
            let end = total.min(self.start + length);
            let hover_inserts = end.saturating_sub(self.start) <= BATCH;
            for index in self.start..end {
                let key = self.book().cells[index].key.clone();
                nodes.push(self.cell(env, &key, index));
                if hover_inserts && index + 1 < end {
                    nodes.push(self.insert_divider(&key));
                }
                self.visible.push(key);
            }
            let roots = self.roots(nodes.clone(), hover_inserts);
            if self.fits(env, &roots) {
                break (roots, nodes.len(), nodes, hover_inserts);
            }
            if self.visible.len() <= 1 {
                return Err(Limit);
            }
            length = self.visible.len() / 2;
            full = false;
        };
        self.register_visible(env);
        let limits = env.caps.limits;
        // 两种输入共用一份配额时，大文件的第一屏单独发送。图片不计入绘制所用的消息。
        if limits.code_inputs.is_none()
            && initial
            && full
            && nodes_len > BATCH
            && self.doc.raw.len() > 1 << 20
            && self.usage.0 < limits.nodes
        {
            let mut first = self.roots(nodes[..4].to_vec(), hover_inserts);
            let at = first.len() - 1;
            first.insert(at, boxed(Vec::new()).with("id", "remaining"));
            self.send_render(env, first);
            let rest = boxed(nodes[4..].to_vec())
                .with("id", "remaining")
                .with("gap", if hover_inserts { 4 } else { 14 });
            self.update(env, "remaining", rest);
        } else {
            self.send_render(env, roots);
        }
        if !initial {
            self.report_status(env);
        }
        Ok(())
    }

    fn send_render(&self, env: &Env, nodes: Vec<Value>) {
        self.send(env, "winc/render", json!({"nodes": nodes, "width": "wide"}));
    }

    fn register_visible(&mut self, env: &Env) {
        self.session.visible = Some(self.visible.keys().clone());
        self.dirty(env, true);
    }

    /// 每次接近页面末尾时，在末尾追加一批单元格。
    pub fn scrolled(&mut self, env: &mut Env, near: &Value) {
        match near {
            Value::Bool(false) => {
                self.near_end = false;
                return;
            }
            Value::Bool(true) => {}
            _ => return,
        }
        let total = self.book().cells.len();
        if self.near_end || self.end() >= total {
            return;
        }
        self.near_end = true;
        let end = self.end();
        let first = &self.book().cells[end];
        if self.editors >= self.editor_limit(env)
            && editable(&first.kind, &first.source)
            && (first.kind != "markdown" || self.editing.contains(&first.key))
        {
            return;
        }
        let keys: Vec<String> = self.visible.iter().cloned().collect();
        let mut nodes: Vec<Value> = Vec::new();
        for (i, key) in keys.iter().enumerate() {
            nodes.push(self.cell(env, key, self.start + i));
        }
        for index in end..total.min(end + BATCH.max(self.visible.len())) {
            let key = self.book().cells[index].key.clone();
            nodes.push(self.cell(env, &key, index));
            self.visible.push(key);
        }
        // 按实际的树收回放不下的内容，不改动已有的编辑器。
        let roots = loop {
            let roots = self.roots(nodes.clone(), false);
            if self.fits(env, &roots) {
                break roots;
            }
            if self.end() == end {
                return;
            }
            for _ in 0..(self.end() - end).div_ceil(2) {
                if let Some(key) = self.visible.pop() {
                    self.discard(env, &key);
                }
                nodes.pop();
            }
        };
        if self.end() == end {
            return;
        }
        self.register_visible(env);
        self.update(env, "cells", roots[roots.len() - 2].clone());
        let nav = self.navigation_node();
        self.update(env, "nav", nav);
        if self.end() == total {
            self.update(env, "footer", roots[roots.len() - 1].clone());
        }
    }

    pub fn prompt(&self, cell: &crate::cell::Cell) -> String {
        if cell.kind != "code" {
            return String::new();
        }
        let count = match self
            .session
            .collector_id(&cell.key)
            .and_then(|id| self.session.collectors.get(id))
        {
            Some(c) => c.execution_count.clone(),
            None => cell.execution_count.clone(),
        };
        if self.is_queued(&cell.key) || self.session.running.contains(&cell.key) {
            return "*".to_owned();
        }
        if count.is_null() {
            String::new()
        } else {
            clip(&util::show(&count), 8)
        }
    }

    /// 输出左侧的编号，高度等于输出区域，使这一行的高度固定。
    fn marker(&self, key: &str, height: i64) -> Value {
        let id = self.name(key, "number");
        let Some(cell) = self.book().cell(key) else {
            return blank(GUTTER).with("id", id);
        };
        let label = self.prompt(cell);
        let live = self.session.collector_id(key);
        let (some, failed) = match live {
            Some(id) => self.session.collectors.get(id).map_or((false, false), |c| {
                (!c.outputs.is_empty(), is_error(c.outputs.last()))
            }),
            None => (!cell.outputs.is_empty(), is_error(cell.outputs.last())),
        };
        let colour = if failed {
            r##"fill="#e5484d""##
        } else {
            r#"fill="currentColor" fill-opacity=".5""#
        };
        let clean: String = label
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '*')
            .collect();
        let display = if clean.is_empty() {
            String::new()
        } else if clean.len() <= 3 {
            format!("[{clean}]")
        } else {
            clean
        };
        let size = if display.len() > 5 { 8 } else { 10 };
        // 编号与输出区域中的第一行对齐。
        let region = self.groups.get(key) != Some(&-1)
            && (self.native.get(key)).is_some_and(|native| !native.nodes.is_empty());
        let top = if region { measure::PAD as i64 / 2 } else { 0 };
        let mut body = String::new();
        if !display.is_empty() {
            body = format!(
                r#"<text x="14" y="{}" text-anchor="middle" font-family="Menlo, Consolas, monospace" font-size="{size}" {colour}>{display}</text>"#,
                top + 12,
            );
        }
        if let Some(time) = self.time(key) {
            body.push_str(&format!(
                r#"<text x="14" y="{}" text-anchor="middle" font-family="Menlo, Consolas, monospace" font-size="8" fill="currentColor" fill-opacity=".5">{time}</text>"#,
                top + 24,
            ));
        }
        let stale = some
            && !self.session.running.contains(key)
            && self.submitted.get(key).is_some_and(|s| *s != cell.source);
        if stale {
            body.push_str(&format!(
                r##"<circle cx="14" cy="{}" r="2.5" fill="#e2a336"/>"##,
                top + if self.time(key).is_some() { 32 } else { 20 },
            ));
        }
        let mut node = drawing(GUTTER, height, &body).with("id", id);
        if stale {
            node.set(
                "hotspots",
                json!([{"x": 0, "y": top, "w": GUTTER, "h": 36, "tooltip": tr("oldOutput")}]),
            );
        }
        node
    }

    /// 最近一次运行的用时，不足一秒时为 `None`。
    fn time(&self, key: &str) -> Option<String> {
        let seconds = self.times.get(key)?.1.as_secs();
        match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
            (0, 0, 0) => None,
            (0, 0, s) => Some(format!("{s}s")),
            (0, m, s) => Some(format!("{m}:{s:02}")),
            (h, m, _) => Some(format!("{h}h{m:02}")),
        }
    }

    /// 单元格左上角的原生图标按钮：当前代码单元与运行中的单元以主题强调色点亮，其余使用轻量悬停样式。
    fn lead(&self, key: &str) -> Value {
        let kind = self.book().cell(key).map_or("raw", |c| c.kind.as_str());
        let selected = self.selected.as_deref() == Some(key);
        let (action, tip, icon, primary) = match kind {
            "code" if self.session.running.contains(key) => ("run", "interrupt", "winc:stop", true),
            "code" => ("run", "runTip", "winc:run", selected),
            "markdown" if self.editing.contains(key) => {
                ("preview", "previewTip", "winc:check", selected)
            }
            "markdown" => ("edit", "edit", "icons/edit.svg", false),
            _ => return blank(GUTTER),
        };
        let id = self.name(key, action);
        button(&id, tr(tip))
            .with("icon", icon)
            .with("compact", true)
            .with("primary", primary)
            .with("subtle", !primary)
            .with("tooltip", tr(tip))
    }

    /// 单元格输出为空时的编号行高度：没有编号且无过期标记时收拢为 1px，避免未运行单元格下方出现空行。
    fn empty_marker_height(&self, key: &str) -> i64 {
        let Some(cell) = self.book().cell(key) else {
            return 1;
        };
        if self.time(key).is_some() {
            return TIMED;
        }
        if !self.prompt(cell).is_empty() {
            return NUMBER;
        }
        1
    }

    pub fn prompts(&mut self, env: &Env, keys: &BTreeSet<String>) {
        let wanted: Vec<String> = self
            .visible
            .iter()
            .filter(|k| keys.contains(*k))
            .filter(|k| self.book().cell(k).is_some_and(|c| c.kind == "code"))
            .cloned()
            .collect();
        for key in wanted {
            let height = if self.live_has_outputs(&key)
                || self.question.as_ref().is_some_and(|q| q.key == key)
            {
                self.row_height(&key)
            } else {
                self.empty_marker_height(&key)
            };
            for node in [self.lead(&key), self.marker(&key, height)] {
                self.update(env, node["id"].as_str().unwrap_or_default(), node.clone());
            }
        }
    }

    /// 一个控件获得了焦点。只有登记在此页面上的控件才算数。
    pub fn focused(&mut self, env: &mut Env, name: &Value) {
        let Some(name) = name.as_str() else {
            return;
        };
        let key = if let Some(q) = self
            .question
            .as_ref()
            .filter(|q| name == q.name || name == format!("{}.send", q.name))
        {
            Some(q.key.clone())
        } else if let Some((_, key)) = self.actions.get(name) {
            Some(key.clone())
        } else {
            self.native
                .iter()
                .find(|(_, n)| n.events.contains_key(name))
                .map(|(k, _)| k.clone())
        };
        if let Some(key) = key
            && self.visible.contains(&key)
            && self.selected.as_deref() != Some(&key)
            && let Some(index) = self.book().index(&key)
        {
            self.advance(env, index);
        }
    }

    /// 选中 `target` 处的单元格，它不在视图内时显示它所在的页面。
    pub fn advance(&mut self, env: &mut Env, target: usize) {
        let Some(key) = self.book().cells.get(target).map(|c| c.key.clone()) else {
            return;
        };
        if !self.visible.contains(&key) {
            let start = self.start;
            self.show_or_fail(env, start, false, Some(target));
            return;
        }
        if self.selected.as_deref() == Some(&key) {
            return;
        }
        let previous = self.selected.replace(key.clone());
        for k in previous
            .iter()
            .chain([&key])
            .filter(|k| self.visible.contains(k))
        {
            let node = self.lead(k);
            if let Some(id) = node["id"].as_str() {
                self.update(env, id, node.clone());
            }
        }
    }

    /// 清除单元格在绘制时登记的内容。
    pub fn discard(&mut self, env: &mut Env, key: &str) {
        self.actions.retain(|_, v| v.1 != key);
        self.menus.remove(key);
        self.documents.remove(key);
        self.tails.remove(key);
        self.sizes.remove(key);
        if let Some(mut native) = self.native.remove(key) {
            native.dispose(&mut env.images);
        }
    }

    /// 收起的代码单元格显示的一行：源码的首个非空行和总行数。
    fn folded_label(&self, source: &str) -> String {
        let count = thousands(source.lines().count().max(1));
        let first = source
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default()
            .trim();
        let mut line = util::head(first, 60).to_owned();
        if util::chars(first) > 60 {
            line.push('…');
        }
        trf("foldedCode", &[("line", &line), ("count", &count)])
    }

    /// 收起或展开代码单元格的源码；收起时保留输出，不可编辑的源码本就没有编辑器。
    pub fn fold_code(&mut self, env: &mut Env, key: &str, folded: bool) {
        let editable_code = self
            .book()
            .cell(key)
            .is_some_and(|c| c.kind == "code" && editable("code", &c.source));
        if editable_code {
            if folded {
                self.editors = self.editors.saturating_sub(1);
            } else {
                self.editors += 1;
            }
        }
        self.book_mut().set_source_hidden(key, folded);
        if folded {
            self.editing.remove(key);
            self.folded.insert(key.to_owned());
        } else {
            self.folded.remove(key);
        }
        self.replace(env, key);
    }

    pub fn replace(&mut self, env: &mut Env, key: &str) {
        let Some(cell) = self.book().cell(key) else {
            return;
        };
        let index = self.book().index(key).unwrap_or(0);
        let more = usize::from(cell.kind == "markdown" && self.editing.contains(key));
        if self.editors + more > self.editor_limit(env) {
            let start = self.start;
            if self.show(env, start, false, false, Some(index)).is_err() {
                env.page_too_large();
            }
            return;
        }
        self.editors += more;
        let size = |page: &Self| page.sizes.get(key).map_or(0, |n| (*n).max(OUTPUT));
        let before = size(self);
        self.discard(env, key);
        let node = self.cell(env, key, index);
        self.usage.0 = (self.usage.0 + size(self)).saturating_sub(before);
        if self.usage.0 > env.caps.limits.nodes {
            let start = self.start;
            self.show_or_fail(env, start, false, Some(index));
            return;
        }
        self.dirty(env, true);
        let id = node["id"].as_str().unwrap_or_default().to_owned();
        self.update(env, &id, node);
    }

    pub fn name(&self, key: &str, action: &str) -> String {
        format!("{}.{}.{}", self.epoch, key, action)
    }

    fn control(&mut self, key: &str, action: &str) -> String {
        self.bind(key, action, action)
    }

    fn bind(&mut self, key: &str, suffix: &str, action: &str) -> String {
        let name = self.name(key, suffix);
        self.actions
            .insert(name.clone(), (action.to_owned(), key.to_owned()));
        name
    }

    fn options(&self, key: &str, index: usize) -> Vec<&'static str> {
        let mut actions = Vec::new();
        let Some(cell) = self.book().cell(key) else {
            return actions;
        };
        if self.book().cells[..index].iter().any(|c| c.kind == "code") {
            actions.push("runAbove");
        }
        if self.book().cells[index + 1..]
            .iter()
            .any(|c| c.kind == "code")
        {
            actions.push("runBelow");
        }
        if cell.kind == "code" && (self.folded.contains(key) || cell.source.lines().count() > 1) {
            actions.push(if self.folded.contains(key) {
                "unfoldCode"
            } else {
                "foldCode"
            });
        }
        if cell.kind == "code" {
            let has_outputs = self.live_has_outputs(key);
            if has_outputs {
                actions.push("copy");
                actions.push(if self.groups.get(key) == Some(&-1) {
                    "load"
                } else {
                    "hide"
                });
            }
            if !self.session.running.contains(key)
                && !self.is_queued(key)
                && (has_outputs || !cell.execution_count.is_null())
            {
                actions.push("clear");
            }
        }
        actions.extend(["before", "after", "afterMarkdown"]);
        for (kind, action) in KINDS.iter().zip(["toCode", "toMarkdown", "toRaw"]) {
            if cell.kind != *kind {
                actions.push(action);
            }
        }
        if index > 0 {
            actions.push("up");
        }
        if index + 1 < self.book().cells.len() {
            actions.push("down");
        }
        actions.push("delete");
        if self
            .removed
            .iter()
            .any(|item| matches!(item, Removed::Cell(..)))
        {
            actions.push("undoDelete");
        }
        if self.removed.iter().any(
            |item| matches!(item, Removed::Outputs(cells) if cells.iter().any(|c| c.cell.key == key)),
        ) {
            actions.push("undoClear");
        }
        actions
    }

    /// 单元格是否有输出，无论是实时的还是已保存的。
    fn live_has_outputs(&self, key: &str) -> bool {
        match self.session.collector_id(key) {
            Some(id) => !self.session.collectors.is_empty_of_outputs(id),
            None => self.book().cell(key).is_some_and(|c| !c.outputs.is_empty()),
        }
    }

    fn menu(&mut self, key: &str, index: usize) -> Value {
        // 选项不同的菜单使用另一个名称，使旧的序号无法触发其他操作。
        let options = self.options(key, index);
        if let Some((node, old)) = self.menus.get(key)
            && *old == options
        {
            return node.clone();
        }
        self.serial += 1;
        let name = self.name(key, &format!("menu{}", self.serial));
        if let Some((old, _)) = self.menus.get(key) {
            let id = old["id"].as_str().unwrap_or_default().to_owned();
            self.actions.shift_remove(&id);
        }
        self.actions
            .insert(name.clone(), ("menu".to_owned(), key.to_owned()));
        let labels: Vec<&str> = options.iter().map(|a| tr(a)).collect();
        let node = json!({"type": "select", "kind": "menu", "compact": true,
            "icon": "icons/more.svg", "tooltip": tr("menu"), "id": name,
            "options": labels});
        self.menus.insert(key.to_owned(), (node.clone(), options));
        node
    }

    pub fn refresh_menu(&mut self, env: &Env, key: &str) {
        let Some((old, _)) = self.menus.get(key).cloned() else {
            return;
        };
        let index = self.book().index(key).unwrap_or(0);
        let menu = self.menu(key, index);
        if old != menu {
            self.dirty(env, true);
            self.update(env, old["id"].as_str().unwrap_or_default(), menu);
        }
    }

    /// 改变类型会丢失内容时的询问。
    fn confirm(&mut self, key: &str) -> Option<Value> {
        let (_, target, token) = self.confirmation.clone().filter(|c| c.0 == key)?;
        let (title, note) = if target == "code" {
            ("loseFiles", "confirmLoseFiles")
        } else {
            ("loseOutput", "confirmLoseOutput")
        };
        let mut choices = vec![boxed(Vec::new())];
        for (action, title) in [("cancel", "cancel"), ("confirm", title)] {
            let name = self.name(key, &format!("{action}{token}"));
            self.actions
                .insert(name.clone(), (action.to_owned(), key.to_owned()));
            choices.push(button(&name, tr(title)).with("primary", action == "confirm"));
        }
        Some(
            boxed(vec![text(tr(note)).with("muted", true), row(choices)])
                .with("style", "card")
                .with("gap", 8),
        )
    }

    /// 代码单元格所属的 Python 文档，不是 Python 代码时为 `None`。同一 notebook 的单元格路径相同，
    /// 由 Winc 按页面中的顺序拼接。
    fn code_document(&self, env: &Env, key: &str) -> Option<Value> {
        let book = self.book();
        let (cell, index) = (book.cell(key)?, book.index(key)?);
        if !env.caps.code_documents
            || cell.kind != "code"
            || !self.is_python()
            || is_magic(&cell.source)
        {
            return None;
        }
        let file = self.location.file_name()?;
        // 名字可能来自页面中没有编辑器的单元格，或由 IPython 提供。
        let unknown = (book.cells.iter().take(self.start)).any(|c| c.kind == "code")
            || (self.folded.iter()).any(|k| book.index(k).is_some_and(|at| at < index))
            || ["display(", "get_ipython("]
                .iter()
                .any(|name| cell.source.contains(name));
        let mut ignore = NOTEBOOK_CODES.to_vec();
        if unknown {
            ignore.extend(UNDEFINED_CODES);
        }
        let mut document = json!({"path": format!("{file}.py"), "skipLines": SKIP,
            "ignoreCodes": ignore});
        if let Some(python) = &self.python {
            document["python"] = json!(python);
        }
        Some(document)
    }

    /// 单元格的编辑器。
    fn editor(&mut self, env: &Env, key: &str, kind: &str, source: &str) -> Value {
        let language = if kind == "code" { &self.language } else { kind };
        let mut node = json!({"type": "code", "editable": true, "text": editor_source(source),
            "language": clip(language, 32)});
        node.set("id", self.control(key, "src"));
        let document = self.code_document(env, key);
        if let Some(document) = &document {
            node.set("document", document.clone());
        }
        self.documents.insert(key.to_owned(), document);
        node
    }

    /// 更新所属文档有变化的编辑器，指定 `only` 时只核对这个单元格。编辑器中的文字和光标不受影响。
    pub fn sync_documents(&mut self, env: &Env, only: Option<&str>) {
        let keys: Vec<String> = match only {
            Some(key) => vec![key.to_owned()],
            None => self.visible.iter().cloned().collect(),
        };
        for key in keys {
            let Some(old) = self.documents.get(&key) else {
                continue;
            };
            if *old == self.code_document(env, &key) {
                continue;
            }
            let Some(cell) = self.book().cell(&key) else {
                continue;
            };
            let (kind, source) = (cell.kind.clone(), cell.source.clone());
            let node = self.editor(env, &key, &kind, &source);
            self.update(env, &self.name(&key, "src"), node);
        }
    }

    /// 一个单元格：图标、正文和菜单一行，代码单元格的输出在下一行。
    pub fn cell(&mut self, env: &mut Env, key: &str, index: usize) -> Value {
        let Some(cell) = self.book().cell(key) else {
            return boxed(Vec::new());
        };
        let (kind, source, attachments) = (
            cell.kind.clone(),
            cell.source.clone(),
            cell.attachments.clone(),
        );
        let output = (kind == "code").then(|| self.output(env, key));
        if let Some(output) = &output {
            self.sizes
                .insert(key.to_owned(), usage(std::slice::from_ref(output)).0);
        }
        for action in ["run", "edit", "preview"] {
            self.control(key, action);
        }
        let mut card = boxed(Vec::new())
            .with("id", self.name(key, "cell"))
            .with("gap", 10);
        let body = if kind == "code" && self.folded.contains(key) {
            let id = self.control(key, "unfoldCode");
            row(vec![
                button(&id, tr("unfoldCode"))
                    .with("compact", true)
                    .with("subtle", true),
                text(&self.folded_label(&source))
                    .with("mono", true)
                    .with("muted", true),
            ])
        } else if !editable(&kind, &source) {
            boxed(vec![
                text(tr("sourceLimit")).with("tone", "warning"),
                text(&clip(&source, 2000)).with("mono", true),
            ])
        } else if kind != "markdown" || self.editing.contains(key) {
            self.editor(env, key, &kind, &source)
        } else {
            card.set("activate", true);
            self.actions.insert(
                self.name(key, "cell"),
                ("activate".to_owned(), key.to_owned()),
            );
            if source.trim().is_empty() {
                text(tr("emptyMarkdown")).with("muted", true)
            } else {
                self.markdown_preview(env, key, &source, attachments.as_deref())
                    .unwrap_or_else(|_| {
                        self.reset(env, key);
                        text(tr("markdownLimit")).with("muted", true)
                    })
            }
        };
        let line = vec![self.lead(key), body, self.menu(key, index)];
        let mut children = vec![row(line)];
        if let Some(output) = output {
            children.push(output);
        } else if let Some(confirm) = self.confirm(key) {
            children.push(row(vec![blank(GUTTER), confirm, blank(SIDE)]));
        }
        card.set("children", children);
        card
    }

    fn markdown_preview(
        &mut self,
        env: &mut Env,
        key: &str,
        source: &str,
        attachments: Option<&Map<String, Value>>,
    ) -> Res<Value> {
        self.reset(env, key);
        let mut native = self.native.remove(key).unwrap_or_else(|| Native::new(""));
        let result = (|| {
            let images = &mut env.images;
            let mut store =
                |mime: &str, data: &str| native.image(images, mime, data).map_err(|_| ());
            let md = render_markdown_cell(
                &Value::String(source.to_owned()),
                attachments,
                Some(&mut store),
            )
            .map_err(|_| Limit)?;
            let preview = native.convert(&mut env.images, &Node::Markdown(md), 0)?;
            self.native.insert(key.to_owned(), native.clone());
            self.check_limits(&mut native, std::slice::from_ref(&preview), false)?;
            Ok(preview)
        })();
        self.native.insert(key.to_owned(), native);
        result
    }

    /// 重新开始转换单元格的输出。
    fn reset(&mut self, env: &mut Env, key: &str) -> Native {
        if let Some(mut old) = self.native.remove(key) {
            old.dispose(&mut env.images);
        }
        let native = Native::new(&self.name(key, "out"));
        self.native.insert(key.to_owned(), native.clone());
        native
    }

    fn text_parts(&self, env: &mut Env, native: &mut Native, result: &Text) -> Res<Vec<Value>> {
        let mut out = Vec::new();
        let mut spans: Vec<Span> = Vec::new();
        let mut length = 0usize;
        for span in &result.spans {
            let mut value = span.text.as_str();
            while !value.is_empty() {
                let part = util::head(value, 100_000 - length);
                let count = util::chars(part);
                spans.push(Span {
                    text: part.to_owned(),
                    ..span.clone()
                });
                length += count;
                value = &value[part.len()..];
                if length == 100_000 {
                    let node = Node::Text(Text {
                        spans: std::mem::take(&mut spans),
                        stream: result.stream.clone(),
                    });
                    out.push(native.convert(&mut env.images, &node, 0)?);
                    length = 0;
                }
            }
        }
        if !spans.is_empty() {
            let node = Node::Text(Text {
                spans,
                stream: result.stream.clone(),
            });
            out.push(native.convert(&mut env.images, &node, 0)?);
        }
        Ok(out)
    }

    /// 为编辑器留出空间，并检查各批次共用的限额。
    fn check_limits(&self, native: &mut Native, nodes: &[Value], expanded: bool) -> Res<()> {
        native.characters = nodes.iter().map(characters).sum();
        let total = size(&Value::Array(nodes.to_vec()));
        if native.controls > 500 || total > if expanded { 3_000_000 } else { 160_000 } {
            return Err(Limit);
        }
        if !expanded && native.characters > 70_000 {
            return Err(Limit);
        }
        let mut all = (0, 0, 0, 0, 0);
        for n in self.native.values() {
            all.0 += n.characters;
            all.1 += n.cells;
            all.2 += n.blocks + n.count;
            all.3 += n.controls;
            all.4 += n.inputs.len();
        }
        if all.0 > 700_000 || all.1 > 48_000 || all.2 > 3_800 || all.3 > 1_500 || all.4 > 50 {
            return Err(Limit);
        }
        Ok(())
    }

    /// 截取文本的最后四十行，以带样式的片段形式。输出本身保持完整。
    fn preview(&self, env: &Env, result: &Text, expanded: bool) -> (Text, usize) {
        let value: String = result.spans.iter().map(|s| s.text.as_str()).collect();
        let lines = value.matches('\n').count() + usize::from(!value.ends_with('\n'));
        if lines <= 2000 {
            let budget = 700_000.min(env.caps.limits.page_text);
            let used: usize = self.native.values().map(|n| n.characters).sum();
            if util::chars(&value) + used <= budget {
                return (result.clone(), 0);
            }
        }
        let hidden = lines.saturating_sub(40);
        if hidden == 0 || expanded {
            return (result.clone(), hidden);
        }
        let keep = 40 + usize::from(value.ends_with('\n'));
        let pieces: Vec<&str> = value.rsplitn(keep + 1, '\n').collect();
        let tail: Vec<&str> = pieces.iter().take(keep).rev().copied().collect();
        let tail = tail.join("\n");
        let mut offset = util::chars(&value) - util::chars(&tail);
        let mut spans = Vec::new();
        for span in &result.spans {
            let length = util::chars(&span.text);
            if offset < length {
                spans.push(Span {
                    text: util::skip(&span.text, offset).to_owned(),
                    ..span.clone()
                });
            }
            offset = offset.saturating_sub(length);
        }
        (
            Text {
                spans,
                stream: result.stream.clone(),
            },
            hidden,
        )
    }

    /// 输出区域开头和结尾的提示与按钮：隐藏的行、被丢弃的输出、其他分组。
    fn output_controls(
        &mut self,
        key: &str,
        hidden: usize,
        start: usize,
        more: bool,
    ) -> (Option<Value>, Option<Value>) {
        let cut = self
            .session
            .collector_id(key)
            .and_then(|id| self.session.collectors.get(id))
            .is_some_and(|c| c.truncated);
        let mut top = Vec::new();
        if start > 0 {
            let name = self.control(key, "older");
            top.push(button(&name, tr("older")));
        }
        if hidden > 0 {
            let action = if self.expanded.contains(key) {
                "foldText"
            } else {
                "showText"
            };
            let name = self.control(key, action);
            let count = thousands(hidden);
            top.push(button(&name, &trf(action, &[("count:,", &count)])));
        }
        if cut {
            top.push(text(tr("truncated")).with("tone", "warning"));
        }
        let end = more.then(|| {
            let name = self.control(key, "newer");
            row(vec![button(&name, tr("newer"))])
        });
        ((!top.is_empty()).then(|| row(top)), end)
    }

    /// 运行中流的末尾，整体解析后截取用于显示。返回节点和它完整显示时的高度。
    fn stream_tail(&mut self, env: &mut Env, key: &str, item: &Value) -> (Value, f64) {
        let mut children = Vec::new();
        let mut hidden = 0usize;
        let mut item = item.clone();
        let whole = item["text"].as_str().unwrap_or_default();
        let (recent, dropped) = stream_suffix(whole, 32_768);
        hidden += util::head(whole, dropped).matches('\n').count();
        item["text"] = Value::String(recent);
        for result in render_output(&item, &RenderContext::default()) {
            let Node::Text(result) = result else {
                continue;
            };
            let (result, lines) = self.preview(env, &result, false);
            hidden += lines;
            let mut spans: Vec<Span> = Vec::new();
            let mut remaining = 8192usize;
            for span in result.spans.iter().rev() {
                let length = util::chars(&span.text);
                let keep = if spans.len() < 256 {
                    remaining.min(length)
                } else {
                    0
                };
                if keep < length {
                    hidden += util::head(&span.text, length - keep).matches('\n').count();
                }
                if keep > 0 {
                    spans.push(Span {
                        text: util::tail(&span.text, keep).to_owned(),
                        ..span.clone()
                    });
                    remaining -= keep;
                }
            }
            spans.reverse();
            let shown = Text {
                spans,
                stream: result.stream.clone(),
            };
            let mut native = Native::new(&self.name(key, "tail"));
            match native.convert(&mut env.images, &Node::Text(shown), 0) {
                Ok(node) => children.push(node),
                // 超出控件容量的 span 仍显示其完整文本。
                Err(Limit) => {
                    let plain: String = result.spans.iter().map(|s| s.text.as_str()).collect();
                    children.push(text(&plain).with("mono", true));
                }
            }
        }
        let need = measure::column(&children, self.column(), &env.metrics)
            + hidden as f64 * env.metrics.mono_line;
        let node = boxed(children)
            .with("id", self.name(key, "tail"))
            .with("gap", 0);
        (node, need)
    }

    /// 输出内容的宽度（逻辑像素）。第一次绘制之前的最大宽度按绘制后的最大宽度计。
    fn column(&self) -> f64 {
        let width = if self.width == UNDRAWN {
            WIDE
        } else {
            self.width
        };
        (width - MARGINS as f64 - measure::INSET).max(160.0)
    }

    /// 采用页面内容一栏的新宽度，重绘因此放不下或重新放得下的输出。
    pub fn set_width(&mut self, width: f64, metrics: &Metrics) {
        let before = self.column();
        self.width = width;
        let after = self.column();
        let clipped = |key: &str, nodes: &[Value], column: f64| {
            (measure::column(nodes, column, metrics) + measure::PAD).ceil() as i64
                > self.row_height(key)
        };
        let keys = self
            .native
            .iter()
            .filter(|(key, n)| clipped(key, &n.nodes, before) != clipped(key, &n.nodes, after))
            .map(|(key, _)| key.clone())
            .collect();
        self.changed(keys);
    }

    /// 界面字号或行高变化后，丢弃按旧度量算出的输出高度并重绘当前页面。
    /// 正在运行的单元格保留当前高度，等它们结束后再按新度量计算。
    pub fn retune_fonts(&mut self, env: &mut Env) {
        let keys: Vec<String> = self
            .book()
            .cells
            .iter()
            .map(|cell| cell.key.clone())
            .filter(|key| !self.session.running.contains(key))
            .collect();
        for key in keys {
            self.heights.remove(&key);
            self.asked.remove(&key);
            self.growing.remove(&key);
            self.opening.remove(&key);
            self.grown.remove(&key);
            self.tails.remove(&key);
        }
        let start = self.start;
        self.show_or_fail(env, start, false, None);
    }

    /// 单元格输出一行的高度。
    fn row_height(&self, key: &str) -> i64 {
        if self.groups.get(key) == Some(&-1) {
            return GUTTER;
        }
        self.heights.get(key).copied().unwrap_or(NUMBER)
    }

    /// 选定输出区域的高度。同一份代码的第一次输出决定高度，运行结束后只允许增高一次。
    fn reserve(&mut self, key: &str, need: f64, stream: bool) -> i64 {
        let running = self.session.running.contains(key);
        let growing = self.growing.contains(key);
        if !running {
            self.growing.remove(key);
        }
        let old = self.heights.get(key).copied();
        let opening = !running && !growing && self.opening.contains(key);
        if let Some(height) = old.filter(|_| !growing && !opening) {
            return height;
        }
        let mut height = if (growing || opening) && stream {
            let need = need.ceil() as i64;
            STEPS.into_iter().find(|s| *s >= need).unwrap_or(REGION)
        } else {
            rounded(need)
        };
        height = height.max(self.asked.get(key).copied().unwrap_or(0));
        if running || opening {
            height = height.max(old.unwrap_or(0));
        }
        if opening {
            if !self.session.in_callback(key) {
                self.opening.remove(key);
            }
            if old.is_some_and(|old| height > old) {
                self.grown.insert(key.to_owned());
            }
        }
        self.heights.insert(key.to_owned(), height);
        height
    }

    /// 展开的标签或分节放得下时增高输出区域。
    pub fn expose(&mut self, env: &mut Env, key: &str) {
        let (_, _, need) = self.output_content(env, key);
        if let Some(height) = self.heights.get_mut(key) {
            *height = (*height).max(rounded(need));
        }
    }

    /// 单元格的输出一行：编号、固定高度的区域和展开图标。
    pub fn output(&mut self, env: &mut Env, key: &str) -> Value {
        let id = self.name(key, "out");
        let (mut children, stream, need) = self.output_content(env, key);
        if let Some(confirm) = self.confirm(key) {
            let height = self.row_height(key).max(GUTTER);
            return row(vec![self.marker(key, height), confirm]).with("id", id);
        }
        if self.groups.get(key) == Some(&-1) && !children.is_empty() {
            return row(vec![self.marker(key, GUTTER), children.remove(0)]).with("id", id);
        }
        let asking = self.question.as_ref().is_some_and(|q| q.key == key);
        if children.is_empty() && !asking {
            if !self.session.running.contains(key) && self.growing.remove(key) {
                self.heights.remove(key);
            }
            let height = self.empty_marker_height(key);
            return row(vec![self.marker(key, height)]).with("id", id);
        }
        let column = self.column();
        let metrics = &env.metrics;
        let mut need = need.max(measure::PAD);
        if asking {
            let input = self.input_node();
            let room = measure::height(&input, column, metrics);
            need += room + measure::GAP;
            children.push(input);
            // 输入框始终完整可见，回答之后区域保持这个高度。
            let room = (room + measure::PAD).ceil() as i64;
            self.asked.insert(key.to_owned(), room);
            if let Some(height) = self.heights.get_mut(key) {
                *height = (*height).max(room);
            }
        }
        if let Some(native) = self.native.get_mut(key) {
            native.nodes = children.clone();
        }
        let height = self.reserve(key, need, stream);
        let clipped = need.ceil() as i64 > height;
        if clipped {
            for node in &mut children {
                measure::fit(node, column, height as f64 - measure::PAD);
            }
        }
        let mut region = boxed(children)
            .with("id", self.name(key, "history"))
            .with("style", "surface")
            .with("scroll", "contain")
            .with("gap", measure::GAP)
            .with("maxHeight", height);
        if stream && self.session.running.contains(key) || asking {
            region.set("anchor", "end");
        }
        let mut nodes = vec![self.marker(key, height), region];
        if clipped && height < TALL || height > REGION {
            let (action, icon) = if height > REGION {
                ("shorter", "icons/shorter.svg")
            } else {
                ("taller", "icons/taller.svg")
            };
            let name = self.control(key, action);
            nodes.push(
                button(&name, tr(action))
                    .with("icon", icon)
                    .with("compact", true)
                    .with("subtle", true)
                    .with("tooltip", tr(action)),
            );
        } else {
            nodes.push(blank(SIDE));
        }
        row(nodes).with("id", id)
    }

    /// 把输出区域改为能放下全部内容的高度，或改回一般的高度。
    pub fn resize(&mut self, env: &mut Env, key: &str, taller: bool) {
        let height = if taller {
            let (_, _, need) = self.output_content(env, key);
            (need.ceil() as i64 + GUTTER).min(TALL)
        } else {
            REGION
        };
        self.heights.insert(key.to_owned(), height);
        self.refresh(env, &BTreeSet::from([key.to_owned()]));
    }

    fn outputs_of(&mut self, key: &str) -> Cow<'_, [Value]> {
        match self.session.collector_id(key) {
            Some(id) => self.session.collectors.display_outputs(id),
            None => Cow::Borrowed(
                self.doc
                    .book
                    .cell(key)
                    .map_or(&[][..], |c| c.outputs.as_slice()),
            ),
        }
    }

    /// 单元格的 `count` 个输出中显示的一段。0 表示最后一段，其余为从头数起的段号。
    fn window(&self, key: &str, count: usize) -> (usize, usize) {
        let last = count.saturating_sub(1) / GROUP;
        let at = match self.groups.get(key) {
            Some(n) if *n > 0 => (*n as usize - 1).min(last),
            _ => last,
        };
        (at * GROUP, count.min((at + 1) * GROUP))
    }

    /// 显示相邻的一段输出。
    pub fn turn(&mut self, key: &str, newer: bool) {
        let count = self.outputs_of(key).len();
        let (start, end) = self.window(key, count);
        let at = start / GROUP;
        let page = if newer { at + 2 } else { at };
        if page * GROUP >= count || (newer && end == count) {
            self.groups.remove(key);
        } else {
            self.groups.insert(key.to_owned(), page.max(1) as i64);
        }
    }

    /// 返回输出的节点、其中是否有文字流，以及完整显示时的高度。
    fn output_content(&mut self, env: &mut Env, key: &str) -> (Vec<Value>, bool, f64) {
        let mut native = self.reset(env, key);
        let collector = self.session.collector_id(key);
        self.tails.remove(key);
        let (count, last_item) = {
            let outputs = self.outputs_of(key);
            (outputs.len(), outputs.last().cloned())
        };
        if count == 0 {
            return (Vec::new(), false, 0.0);
        }
        let group = self.groups.get(key).copied().unwrap_or(0);
        if group < 0 {
            let name = self.control(key, "load");
            return (vec![button(&name, tr("load"))], false, 0.0);
        }
        let streaming = self.session.running.contains(key)
            && last_item
                .as_ref()
                .is_some_and(|l| l["output_type"] == "stream")
            && group == 0;
        let (start, end) = self.window(key, count);
        let stop = if streaming { end - 1 } else { end };
        let (items, stream) = {
            let outputs = self.outputs_of(key);
            (
                outputs[start..stop.max(start)].to_vec(),
                outputs[start..end]
                    .iter()
                    .any(|o| o["output_type"] == "stream"),
            )
        };
        let mut nodes: Vec<Value> = Vec::new();
        let mut hidden = 0usize;
        let expanded = self.expanded.contains(key);
        for item in &items {
            let mut part = native.fork();
            let mut pieces: Vec<Value> = Vec::new();
            let mut folded = 0usize;
            let attempt: Res<()> = (|| {
                if !item.is_object() {
                    return Err(Limit);
                }
                let widgets =
                    collector.map(|_| &self.session.widgets as &dyn crate::outputs::WidgetView);
                let ctx = RenderContext {
                    widgets,
                    trusted: collector.is_some(),
                    ..RenderContext::default()
                };
                let results = render_output(item, &ctx);
                if results.is_empty()
                    && item["output_type"] != "stream"
                    && !LOADER_MIMES.iter().any(|m| item["data"].get(*m).is_some())
                {
                    pieces.push(text(tr("unsupported")).with("muted", true));
                }
                for result in results {
                    if let Node::Text(t) = &result {
                        let (t, lines) = self.preview(env, t, expanded);
                        folded += lines;
                        pieces.extend(self.text_parts(env, &mut part, &t)?);
                        continue;
                    }
                    pieces.push(part.convert(&mut env.images, &result, 0)?);
                }
                self.native.insert(key.to_owned(), part.clone());
                let mut all = nodes.clone();
                all.extend(pieces.iter().cloned());
                self.check_limits(&mut part, &all, true)?;
                self.native.insert(key.to_owned(), part.clone());
                Ok(())
            })();
            if attempt.is_err() {
                part.dispose(&mut env.images);
                self.native.insert(key.to_owned(), native.clone());
                nodes.push(text(tr("broken")).with("muted", true));
                continue;
            }
            part.keys.extend(native.keys.clone());
            native = part;
            nodes.extend(pieces);
            hidden += folded;
        }
        self.native.insert(key.to_owned(), native);
        let (top, end) = self.output_controls(key, hidden, start, end < count);
        align(&mut nodes);
        let mut children: Vec<Value> = top.into_iter().chain(nodes).chain(end).collect();
        let mut need = measure::column(&children, self.column(), &env.metrics) + measure::PAD;
        if streaming && let Some(item) = &last_item {
            let (tail, room) = self.stream_tail(env, key, item);
            if let Some(id) = collector {
                let layout = self.session.collectors.get(id).map_or(0, |c| c.layout);
                self.tails
                    .insert(key.to_owned(), ((id, count, start, layout), need));
            }
            children.push(tail);
            need += room;
        }
        (children, stream, need)
    }

    /// 重绘单元格的输出区域。
    pub fn refresh(&mut self, env: &mut Env, keys: &BTreeSet<String>) {
        let wanted: Vec<String> = self
            .visible
            .iter()
            .filter(|k| keys.contains(*k))
            .cloned()
            .collect();
        for key in wanted {
            if self.book().cell(&key).is_none_or(|c| c.kind != "code") {
                continue;
            }
            // 新的输出到来之前保留上一次的内容。
            if self.session.running.contains(&key)
                && self.heights.contains_key(&key)
                && !self.live_has_outputs(&key)
                && self.question.as_ref().is_none_or(|q| q.key != key)
            {
                self.refresh_menu(env, &key);
                self.prompts(env, &BTreeSet::from([key]));
                continue;
            }
            let collector = self.session.collector_id(&key);
            if let (Some(id), Some((sig, above))) = (collector, self.tails.get(&key).cloned())
                && self.session.running.contains(&key)
                && self.groups.get(&key).copied().unwrap_or(0) == 0
                && self.native.get(&key).is_some_and(|n| n.events.is_empty())
            {
                let (count, last, start) = {
                    let outputs = self.session.collectors.display_outputs(id);
                    (
                        outputs.len(),
                        outputs.last().cloned(),
                        outputs.len().saturating_sub(1) / GROUP * GROUP,
                    )
                };
                let layout = self.session.collectors.get(id).map_or(0, |c| c.layout);
                if sig == (id, count, start, layout)
                    && let Some(item) = last
                {
                    let (tail, room) = self.stream_tail(env, &key, &item);
                    let height = self.row_height(&key);
                    if !self.growing.contains(&key)
                        || height == REGION
                        || above + room <= height as f64
                    {
                        let id = tail["id"].as_str().unwrap_or_default().to_owned();
                        self.update(env, &id, tail);
                        continue;
                    }
                }
            }
            let previous = self.native.get(&key).cloned();
            let node = self.output(env, &key);
            let fields: usize = self.native.values().map(|n| n.inputs.len()).sum::<usize>()
                + usize::from(self.question.is_some());
            let count = usage(std::slice::from_ref(&node)).0;
            let before = self.sizes.insert(key.clone(), count).unwrap_or(OUTPUT);
            self.usage.0 = (self.usage.0 + count.max(OUTPUT)).saturating_sub(before.max(OUTPUT));
            if self.input_count(env, fields, self.editors) > env.caps.limits.inputs
                || self.usage.0 > env.caps.limits.nodes
            {
                // 等待输入的单元格必须留在页面上。
                let asking = self.question.as_ref().map(|q| &q.key);
                let target = asking.or(self.selected.as_ref());
                let target = target.filter(|k| self.visible.contains(k));
                let index = self.book().index(target.unwrap_or(&key));
                let start = self.start;
                if self.show(env, start, false, false, index).is_err() {
                    env.page_too_large();
                }
                return;
            }
            self.refresh_menu(env, &key);
            let lead = self.lead(&key);
            self.update(env, &self.name(&key, "run"), lead);
            let id = node["id"].as_str().unwrap_or_default().to_owned();
            self.update(env, &id, node);
            if let Some(previous) = previous
                && let Some(now) = self.native.get(&key)
            {
                for (name, value) in &now.inputs {
                    if previous.inputs.get(name).is_some_and(|old| old != value) {
                        self.send(env, "winc/setInput", json!({"id": name, "value": value}));
                    }
                }
            }
        }
    }
}
