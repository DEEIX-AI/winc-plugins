//! 单个标签页：编辑、运行队列、内核状态和输出的刷新。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::ansi::{apply_control, parse_ansi};
use crate::cell::Cell;
use crate::collector::CollectorId;
use crate::document::Document;
use crate::env::{Answer, Cont, Env, Event};
use crate::kernel::spec::{self, Info, Spec};
use crate::kernel::{self, Died, Kernel, Launch, remote, setup};
use crate::lang::{tr, trf};
use crate::msg::Msg;
use crate::native::{Native, NodeExt, Target, boxed, button, text};
use crate::variables;
use crate::view::{Visible, editor_source, row};

static EPOCHS: AtomicU64 = AtomicU64::new(0);
pub const FRAME: Duration = Duration::from_millis(80);

/// 更新运行用时的间隔。
const SECOND: Duration = Duration::from_secs(1);

/// 可以撤销的删除：一个单元格及其位置，或清除输出之前的单元格。
#[derive(Clone, Debug)]
pub enum Removed {
    Cell(usize, Box<Kept>),
    Outputs(Vec<Kept>),
}

/// 清除或删除之前的单元格及其输出区域的状态。
#[derive(Clone, Debug)]
pub struct Kept {
    pub cell: Cell,
    collector: Option<CollectorId>,
    height: Option<i64>,
    submitted: Option<String>,
}

/// notebook 的位置：本地路径或主机上的文件。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Location {
    pub path: Option<String>,
    pub remote: Option<Value>,
}

impl Location {
    pub fn host(&self) -> Option<&str> {
        self.remote.as_ref()?["host"].as_str()
    }

    /// notebook 的文件名。
    pub fn file_name(&self) -> Option<&str> {
        let remote = || self.remote.as_ref()?["path"].as_str();
        let path = self.path.as_deref().or_else(remote)?;
        path.rsplit(['/', '\\']).next()
    }

    /// 主机上的 notebook 所在的文件夹。
    fn remote_folder(&self) -> String {
        let path = self.remote.as_ref().and_then(|r| r["path"].as_str());
        remote::folder_of(path.unwrap_or_default())
    }

    pub fn to_params(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("path".to_owned(), json!(self.path));
        map.insert("remote".to_owned(), json!(self.remote));
        map
    }
}

/// 主机上的 notebook 所用的本机内核名称的前缀。
const LOCAL: &str = "local/";

/// notebook 所在的文件夹，其内核在其中运行。
fn folder_of(path: &str) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path));
    path.parent().map(PathBuf::from).unwrap_or(path)
}

/// 输出的纯文本，用于剪贴板。返回结果的消息 key 和文本。
pub fn output_text(outputs: &[Value]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for output in outputs {
        if !output.is_object() {
            continue;
        }
        let value = match output["output_type"].as_str() {
            Some("stream") => crate::outputs::join(&output["text"]),
            Some("error") => {
                let lines: Vec<String> = output["traceback"]
                    .as_array()
                    .map(|a| a.iter().map(crate::util::show).collect())
                    .unwrap_or_default();
                if lines.is_empty() {
                    trf(
                        "detail",
                        &[
                            ("label", &crate::util::show(&output["ename"])),
                            ("value", &crate::util::show(&output["evalue"])),
                        ],
                    )
                } else {
                    lines.join("\n")
                }
            }
            _ => crate::outputs::join(&output["data"]["text/plain"]),
        };
        if !value.is_empty() {
            if parts.last().is_some_and(|p| !p.ends_with('\n')) {
                parts.push("\n".to_owned());
            }
            parts.extend(
                parse_ansi(&apply_control(&value))
                    .into_iter()
                    .map(|s| s.text),
            );
        }
    }
    (!parts.is_empty()).then(|| parts.concat())
}

/// 把文本放入系统剪贴板。返回结果的消息 key。
pub fn copy_to_clipboard(text: &str) -> &'static str {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let tools: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else if cfg!(windows) {
        &[("clip", &[])]
    } else {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["-b"]),
        ]
    };
    let mut result = "noClipboard";
    for (name, args) in tools {
        let Some(path) = which(name) else {
            continue;
        };
        let bytes: Vec<u8> = if *name == "clip" {
            text.encode_utf16().flat_map(u16::to_le_bytes).collect()
        } else {
            text.as_bytes().to_vec()
        };
        let run = || -> std::io::Result<bool> {
            let mut child = Command::new(&path)
                .args(*args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(&bytes)?;
            }
            Ok(child.wait()?.success())
        };
        match run() {
            Ok(true) => return "copied",
            _ => result = "copyFailed",
        }
    }
    result
}

fn which(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .flat_map(|dir| {
            let plain = dir.join(name);
            let exe = dir.join(format!("{name}.exe"));
            [plain, exe]
        })
        .find(|p| p.is_file())
}

/// 提交执行的源码，按提交顺序排列，并按单元格记录未完成请求的数量。
#[derive(Debug, Default)]
pub struct RunQueue {
    pub jobs: VecDeque<(String, String)>,
    pub counts: BTreeMap<String, usize>,
    pub run_all: bool,
}

impl RunQueue {
    /// 添加单元格，形式为 `(key, source)`。指定 `run_all` 时跳过已在等待的单元格，否则换成新的源码。返回提
    /// 交的单元格。
    pub fn append(&mut self, cells: &[(String, String)], run_all: bool) -> BTreeSet<String> {
        self.run_all |= run_all;
        let mut added = BTreeSet::new();
        for (key, source) in cells {
            if run_all && self.counts.contains_key(key) {
                continue;
            }
            added.insert(key.clone());
            if let Some(job) = self.jobs.iter_mut().find(|job| job.0 == *key) {
                job.1 = source.clone();
                continue;
            }
            self.jobs.push_back((key.clone(), source.clone()));
            *self.counts.entry(key.clone()).or_insert(0) += 1;
        }
        added
    }

    pub fn finish(&mut self, key: &str) {
        if let Some(n) = self.counts.get_mut(key) {
            *n -= 1;
            if *n == 0 {
                self.counts.remove(key);
            }
        }
    }
}

/// 内核的输入请求，在一个单元格的输出中等待回答。
#[derive(Clone, Debug)]
pub struct Question {
    pub name: String,
    pub prompt: String,
    pub password: bool,
    pub key: String,
    pub collector: CollectorId,
    pub resize: bool,
}

/// 内核启动或重启进行到哪一步。
#[derive(Debug)]
pub enum Step {
    /// 正在查找主机上的内核。
    Finding(u64),
    Restarting,
    Starting,
    Setup(String),
}

#[derive(Debug)]
pub struct Ensure {
    pub restart: bool,
    pub step: Step,
}

/// 任务所等待的对象。
#[derive(Debug)]
pub enum Phase {
    /// 已创建但尚未开始，在处理完当前事件时开始。
    Scheduled,
    Waiting(u64),
    Ensure(Ensure),
    Run {
        key: String,
        msg_id: String,
        collector: CollectorId,
    },
    /// 正在查找主机上的内核，之后让用户选择。
    Finding(u64),
    Pick {
        request: u64,
        names: Vec<String>,
    },
}

#[derive(Debug)]
pub enum JobKind {
    Execute(u64),
    Restart,
    Choose,
}

#[derive(Debug)]
pub struct Job {
    pub id: u64,
    pub kind: JobKind,
    pub previous: Option<u64>,
    pub phase: Phase,
}

/// 单元格的显示和聚焦位置，按发给 Winc 的请求顺序。
#[derive(Debug)]
pub struct Reveal {
    pub key: String,
    /// 显示之后是否把焦点放进单元格的编辑器。
    pub focus: bool,
}

#[derive(Debug)]
pub enum NavStep {
    Reveal(u64),
    Focus(u64),
}

#[derive(Debug)]
pub struct Navigation {
    pub target: Reveal,
    pub step: NavStep,
}

/// 流末尾绘制所依据的内容：收集器、输出数量、该组的第一个输出和布局计数。
pub type Signature = (CollectorId, usize, usize, u64);

pub struct Page {
    pub tab: u64,
    pub location: Location,
    pub epoch: u64,
    pub doc: Document,
    pub version: u64,
    pub revision: u64,
    pub state: &'static str,
    pub preparing: bool,
    pub last_event: u64,
    pub kernel: String,
    pub language: String,
    /// 内核的 Python 解释器在 notebook 所在主机上的路径。
    pub python: Option<String>,
    pub session: crate::session::Session,
    pub pending: BTreeSet<String>,
    pub flush_due: Option<Instant>,
    /// 各单元格最近一次运行的开始时刻和用时。
    pub(crate) times: HashMap<String, (Instant, Duration)>,
    /// 下一次更新运行用时的时刻。
    pub clock_due: Option<Instant>,
    pub jobs: Vec<Job>,
    pub job: Option<u64>,
    job_serial: u64,
    pub closed: bool,
    pub saving: bool,
    pub specs: BTreeMap<String, Info>,
    /// 最近一次在主机上找到的内核。
    found: BTreeMap<String, Spec>,
    find_serial: u64,
    pub queue: Option<RunQueue>,
    queue_serial: u64,
    pub navigation: VecDeque<Reveal>,
    pub navigating: Option<Navigation>,
    pub submitted: HashMap<String, String>,
    pub question: Option<Question>,
    pub answer: String,
    pub kernel_serial: u64,
    pub jumping: Option<u64>,
    // 视图保存的内容
    pub start: usize,
    pub near_end: bool,
    pub visible: Visible,
    pub editing: HashSet<String>,
    pub folded: HashSet<String>,
    pub groups: HashMap<String, i64>,
    pub expanded: HashSet<String>,
    pub removed: Vec<Removed>,
    pub confirmation: Option<(String, String, u64)>,
    pub native: HashMap<String, Native>,
    pub actions: IndexMap<String, (String, String)>,
    pub menus: HashMap<String, (Value, Vec<&'static str>)>,
    /// 页面中各编辑器所属的文档。
    pub documents: HashMap<String, Option<Value>>,
    pub tails: HashMap<String, (Signature, f64)>,
    /// 输出区域的高度（逻辑像素）。
    pub heights: HashMap<String, i64>,
    /// 正在产生第一次输出的单元格，区域可以增高。
    pub growing: HashSet<String>,
    /// 运行结束后有了新内容，区域可以增高的单元格。
    pub opening: HashSet<String>,
    /// 运行结束后区域已经增高过的单元格。
    pub grown: HashSet<String>,
    /// 最近一次运行之前 `submitted` 中的源码。
    previous: HashMap<String, String>,
    /// 各单元格输入框的高度。
    pub asked: HashMap<String, i64>,
    /// 视图中各代码单元格输出行的节点数。
    pub sizes: HashMap<String, usize>,
    /// 页面内容一栏的宽度，不含两侧留白（逻辑像素）。
    pub width: f64,
    pub serial: u64,
    pub selected: Option<String>,
    pub usage: (usize, usize, usize, usize),
    pub editors: usize,
}

impl Page {
    pub fn new(tab: u64, location: Location, doc: Document, version: u64) -> Self {
        let book = &doc.book;
        let kernel = book.kernel_name().unwrap_or_else(|| "python3".to_owned());
        let language = book.language().unwrap_or_else(|| {
            if kernel == "python3" {
                "python".to_owned()
            } else {
                String::new()
            }
        });
        let session = crate::session::Session::new(location.path.as_deref().map(folder_of));
        let folded: HashSet<String> = book
            .cells
            .iter()
            .filter(|cell| cell.kind == "code" && cell.source_hidden())
            .map(|cell| cell.key.clone())
            .collect();
        Self {
            tab,
            location,
            epoch: EPOCHS.fetch_add(1, Ordering::Relaxed),
            revision: book.rev(),
            doc,
            version,
            state: "off",
            preparing: false,
            last_event: version,
            kernel,
            language,
            python: None,
            session,
            pending: BTreeSet::new(),
            flush_due: None,
            times: HashMap::new(),
            clock_due: None,
            jobs: Vec::new(),
            job: None,
            job_serial: 0,
            closed: false,
            saving: false,
            specs: BTreeMap::new(),
            found: BTreeMap::new(),
            find_serial: 0,
            queue: None,
            queue_serial: 0,
            navigation: VecDeque::new(),
            navigating: None,
            submitted: HashMap::new(),
            question: None,
            answer: String::new(),
            kernel_serial: 0,
            jumping: None,
            start: 0,
            near_end: false,
            visible: Visible::default(),
            editing: HashSet::new(),
            folded,
            groups: HashMap::new(),
            expanded: HashSet::new(),
            removed: Vec::new(),
            confirmation: None,
            native: HashMap::new(),
            actions: IndexMap::new(),
            menus: HashMap::new(),
            documents: HashMap::new(),
            tails: HashMap::new(),
            heights: HashMap::new(),
            growing: HashSet::new(),
            opening: HashSet::new(),
            grown: HashSet::new(),
            previous: HashMap::new(),
            asked: HashMap::new(),
            sizes: HashMap::new(),
            width: 1200.0,
            serial: 0,
            selected: None,
            usage: (0, 0, 0, 0),
            editors: 0,
        }
    }

    pub fn book(&self) -> &crate::model::Notebook {
        &self.doc.book
    }

    pub fn book_mut(&mut self) -> &mut crate::model::Notebook {
        &mut self.doc.book
    }

    /// 队列中有请求的单元格。
    pub fn queued(&self) -> BTreeSet<String> {
        self.queue
            .as_ref()
            .map(|q| q.counts.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn has_queue(&self) -> bool {
        self.queue.as_ref().is_some_and(|q| !q.counts.is_empty())
    }

    pub fn is_queued(&self, key: &str) -> bool {
        self.queue
            .as_ref()
            .is_some_and(|q| q.counts.contains_key(key))
    }

    /// 发送关于此标签页的消息，页面已关闭时不发送。
    pub fn send(&self, env: &Env, method: &str, params: Value) {
        if self.closed {
            return;
        }
        let mut map = Map::new();
        map.insert("page".to_owned(), json!("notebook"));
        map.insert("tab".to_owned(), json!(self.tab));
        if let Value::Object(extra) = params {
            map.extend(extra);
        }
        env.send(method, Value::Object(map));
    }

    pub fn input_node(&self) -> Value {
        let Some(q) = &self.question else {
            return boxed(Vec::new());
        };
        let label = tr(if q.password {
            "passwordPrompt"
        } else {
            "inputPrompt"
        });
        let field = json!({"type": "input", "id": q.name, "kind": if q.password { "password" } else { "text" }, "value": ""});
        let prompt = if q.prompt.is_empty() {
            label.to_owned()
        } else {
            crate::util::clip(&q.prompt, 2000)
        };
        boxed(vec![
            text(&prompt).with("mono", true),
            row(vec![
                field,
                button(&format!("{}.send", q.name), tr("submit"))
                    .with("icon", "winc:send")
                    .with("compact", true)
                    .with("primary", true)
                    .with("tooltip", tr("submit")),
            ]),
        ])
        .with("id", "stdin")
        .with("style", "card")
        .with("gap", 8)
    }

    /// 为正在运行的单元格中内核的输入请求打开一个提问。没有单元格在运行，或有多个在运行时不提问。
    fn ask(&mut self, env: &mut Env, prompt: &str, password: bool) {
        if self.closed || self.session.running.len() != 1 {
            return;
        }
        let key = self
            .session
            .running
            .iter()
            .next()
            .cloned()
            .unwrap_or_default();
        let Some(collector) = self.session.collector_id(&key) else {
            return;
        };
        self.serial += 1;
        let name = format!("{}.stdin{}", self.epoch, self.serial);
        self.answer.clear();
        self.groups.remove(&key);
        self.tails.remove(&key);
        self.navigation.clear();
        self.go(key.clone(), true);
        let limits = env.caps.limits;
        let (nodes, controls, inputs, chars) = self.usage;
        let resize = inputs >= limits.inputs
            || controls + 3 > limits.controls
            || nodes + 6 > limits.nodes
            || chars + 2100 > limits.page_text;
        self.question = Some(Question {
            name,
            prompt: prompt.to_owned(),
            password,
            key: key.clone(),
            collector,
            resize,
        });
        let index = self.book().index(&key);
        if resize || !self.visible.contains(&key) {
            if let Some(index) = index {
                let start = self.start;
                if self.show(env, start, false, false, Some(index)).is_err() {
                    env.page_too_large();
                }
            }
        } else {
            self.refresh(env, &BTreeSet::from([key]));
        }
    }

    /// 结束提问。`answer` 是用户提交的内容，取消时为空。
    fn finish_question(&mut self, env: &mut Env, answer: Option<String>) {
        let Some(q) = self.question.take() else {
            return;
        };
        if let Some(answer) = &answer {
            if self.session.collector_id(&q.key) == Some(q.collector) {
                let shown = format!(
                    "{}{}",
                    crate::util::clip(&q.prompt, 2000),
                    if q.password { "" } else { answer.as_str() }
                );
                self.session.collectors.echo(q.collector, &shown);
            }
            if let Some(kernel) = self.session.kernel.as_mut() {
                kernel.send_input_reply(answer);
            }
        }
        self.answer.clear();
        if !self.closed {
            self.tails.remove(&q.key);
            if q.resize {
                let start = self.start;
                if self.show(env, start, false, false, None).is_err() {
                    env.page_too_large();
                }
            } else {
                self.refresh(env, &BTreeSet::from([q.key]));
            }
        }
    }

    /// 处理可能回答当前提问的事件。返回该事件是否属于它。
    fn answer_event(&mut self, env: &mut Env, method: &str, params: &Value) -> bool {
        let Some(q) = &self.question else {
            return false;
        };
        let name = q.name.clone();
        let target = params["id"].as_str().unwrap_or_default();
        if target != name && target != format!("{name}.send") {
            return false;
        }
        if target == name && matches!(method, "winc/input" | "winc/submit") {
            self.answer = params["value"].as_str().unwrap_or_default().to_owned();
            if method == "winc/submit" {
                let answer = self.answer.clone();
                self.finish_question(env, Some(answer));
            }
        } else if method == "winc/click" && target == format!("{name}.send") {
            let answer = self.answer.clone();
            self.finish_question(env, Some(answer));
        }
        true
    }

    pub fn cancel_input(&mut self, env: &mut Env) {
        if self.question.is_some() {
            self.finish_question(env, None);
        }
    }

    /// 滚动到单元格 `key`，`focus` 为真时把光标放进它的编辑器或输入框。
    fn go(&mut self, key: String, focus: bool) {
        self.navigation.push_back(Reveal { key, focus });
    }

    /// `index` 之后第一个显示着编辑器的单元格，没有时为紧接着的一个。
    fn following(&self, index: usize) -> usize {
        let cells = &self.book().cells;
        (index + 1..cells.len())
            .find(|at| cells[*at].kind != "markdown" || self.editing.contains(&cells[*at].key))
            .unwrap_or(index + 1)
    }

    /// 把正在运行的单元格已有的输出写入文档。
    pub fn keep_partial(&mut self) {
        let running: Vec<String> = self.session.running.iter().cloned().collect();
        for key in running {
            // 还没有新输出时，文档中保留上一次的输出。
            if let Some(id) = self.session.collector_id(&key)
                && !self.session.collectors.is_empty_of_outputs(id)
            {
                let Self { session, doc, .. } = self;
                session.commit(&mut doc.book, &key, id);
            }
        }
    }

    /// 运行没有正常结束。保留已有的输出，还没有输出时文档中仍是上一次的内容。
    fn abandon(&mut self, key: String, collector: CollectorId) {
        if self.session.collectors.is_empty_of_outputs(collector) {
            if (self.book().cell(&key)).is_some_and(|c| !c.outputs.is_empty()) {
                self.growing.remove(&key);
            }
            if let Some(source) = self.previous.remove(&key) {
                self.submitted.insert(key.clone(), source);
            }
        }
        self.keep_partial();
        self.session.forget(&key);
        self.changed(BTreeSet::from([key]));
    }

    /// 队列因单元格 `key` 出错而停止：页面在前台时滚动到这个单元格，否则显示提示。
    fn failed(&mut self, env: &mut Env, key: &str, error: &str) {
        if env.active == Some(self.tab) {
            if !self.visible.contains(key)
                && let Some(index) = self.book().index(key)
            {
                self.show_or_fail(env, index, false, Some(index));
            }
            self.go(key.to_owned(), false);
            return;
        }
        let file = self.location.file_name().unwrap_or_default();
        let message = trf("detail", &[("label", file), ("value", error)]);
        env.send("winc/notify", json!({"level": "error", "message": message}));
    }

    /// 所选内核的显示名称。
    fn kernel_title(&self) -> &str {
        self.specs
            .get(&self.kernel)
            .map(|info| info.display_name.as_str())
            .or_else(|| self.book().kernel_title())
            .unwrap_or(&self.kernel)
    }

    pub fn status_text(&self) -> String {
        let title = self.kernel_title();
        let mut name = crate::util::clip(title, 30);
        if name.len() < title.len() {
            name.push('…');
        }
        trf("kernel", &[("kernel", &name), ("state", tr(self.state))])
    }

    /// 内核报告了自己的状态。
    pub fn kernel_status(&mut self, env: &mut Env, state: &str) {
        let known = ["busy", "idle", "restarting", "dead"];
        if self.preparing || !known.contains(&state) {
            return;
        }
        let state = known
            .iter()
            .find(|s| **s == state)
            .copied()
            .unwrap_or("idle");
        self.status(env, state);
        if state == "dead" && !self.closed {
            env.notice("died");
        }
    }

    pub fn status(&mut self, env: &mut Env, state: &'static str) {
        if self.closed || state == self.state {
            return;
        }
        self.state = state;
        self.report_status(env);
    }

    /// 在此标签页位于前台时，把状态文本告知 Winc。
    pub fn report_status(&self, env: &Env) {
        if env.active != Some(self.tab) {
            return;
        }
        env.send(
            "winc/setStatus",
            json!({"id": "kernel", "text": self.status_text(), "tooltip": tr("choose")}),
        );
    }

    /// 需要重绘的单元格，稍后进行。
    pub fn changed(&mut self, keys: BTreeSet<String>) {
        if self.closed {
            return;
        }
        self.pending.extend(keys);
        if self.flush_due.is_none() {
            self.flush_due = Some(Instant::now() + FRAME);
        }
    }

    pub fn flush(&mut self, env: &mut Env) {
        self.flush_due = None;
        if self.closed {
            return;
        }
        if self.revision != self.book().rev() {
            self.acknowledge(env, None);
        }
        let keys = std::mem::take(&mut self.pending);
        self.refresh(env, &keys);
    }

    /// 更新运行中的单元格旁的用时。
    pub fn clock(&mut self, env: &Env, now: Instant) {
        let running = &self.session.running;
        self.clock_due = (!self.closed && !running.is_empty()).then(|| now + SECOND);
        for (_, (start, spent)) in self.times.iter_mut().filter(|(k, _)| running.contains(*k)) {
            *spent = now - *start;
        }
        self.prompts(env, &self.session.running.clone());
    }

    pub fn acknowledge(&mut self, env: &Env, version: Option<u64>) {
        self.revision = self.book().rev();
        self.version = match version {
            Some(v) => self.version.max(v),
            None => self.version + 1,
        };
        self.dirty(env, false);
    }

    pub fn move_to(&mut self, env: &Env, location: Location) {
        let was_remote = self.location.host().is_some();
        if self.location.host() != location.host() {
            self.found.clear();
            self.python = None;
        }
        self.session.path = location.path.as_deref().map(folder_of);
        self.location = location;
        self.sync_documents(env, None);
        // 运行中的本机内核在 notebook 移到主机后仍是本机的内核。
        let name = match (was_remote, self.location.host().is_some()) {
            (false, true) if self.session.kernel.is_some() => format!("{LOCAL}{}", self.kernel),
            (true, false) => self.kernel.trim_start_matches(LOCAL).to_owned(),
            _ => return,
        };
        if let Some(info) = self.specs.remove(&self.kernel) {
            self.specs.insert(name.clone(), info);
        }
        self.kernel = name;
    }

    /// 结束页面。任务停止，内核关闭。
    pub fn close(&mut self, env: &mut Env) {
        self.closed = true;
        self.cancel_input(env);
        self.flush_due = None;
        self.view_close(env);
        self.jobs.clear();
        self.navigation.clear();
        self.navigating = None;
        self.jumping = None;
        self.session.shutdown();
    }

    /// 启动处理事件期间安排的工作：任务和导航。
    pub fn pump(&mut self, env: &mut Env) {
        loop {
            let next = self
                .jobs
                .iter()
                .find(|j| matches!(j.phase, Phase::Scheduled))
                .map(|j| j.id);
            if let Some(id) = next {
                self.begin_job(env, id);
                continue;
            }
            if self.navigating.is_none()
                && let Some(target) = self.navigation.pop_front()
            {
                self.begin_navigation(env, target);
                continue;
            }
            break;
        }
    }

    fn fail(&mut self, env: &mut Env) {
        env.notice("failed");
    }

    // 来自 Winc 的事件

    pub fn activate(&mut self, env: &mut Env, name: &Value) {
        let Some(name) = name.as_str() else {
            return;
        };
        let Some((action, key)) = self.actions.get(name).cloned() else {
            return;
        };
        if action != "activate" || !self.visible.contains(&key) {
            return;
        }
        self.cell_event(env, "edit", &key, "winc/click", &Value::Null);
    }

    pub fn event(&mut self, env: &mut Env, method: &str, params: &Value) {
        if self.question.is_some() && self.answer_event(env, method, params) {
            return;
        }
        let name = params["id"].as_str();
        let version = params["version"].as_u64();
        if version.is_some_and(|v| v <= self.last_event) {
            return;
        }
        let before = self.book().rev();
        if let Some(v) = version {
            self.last_event = v;
            self.version = self.version.max(v);
        }
        let epoch_prefix = format!("{}.", self.epoch);
        if let Some(name) = name.filter(|n| {
            method == "winc/input" && n.starts_with(&epoch_prefix) && n.ends_with(".src")
        }) {
            let key = name.split('.').nth(1).unwrap_or_default().to_owned();
            if self.book().contains(&key) {
                self.cell_event(env, "src", &key, method, &params["value"]);
            }
        } else if let Some((action, key)) = name.and_then(|n| self.actions.get(n)).cloned() {
            self.cell_event(env, &action, &key, method, &params["value"]);
        } else if method == "winc/click"
            && name.is_some_and(|n| {
                [
                    "add",
                    "addMarkdown",
                    "prevPage",
                    "nextPage",
                    "nextPageEnd",
                    "jump",
                    "undo",
                ]
                .contains(&n)
            })
        {
            self.command(env, name.unwrap_or_default());
        } else {
            self.widget(env, name, method, params);
        }
        if version.is_some() || self.book().rev() != before {
            self.acknowledge(env, version);
        }
    }

    /// 工具栏按钮触发的动作。
    pub fn action(&mut self, env: &mut Env, params: &Value) {
        let version = params["version"].as_u64();
        let before = self.book().rev();
        if let Some(v) = version {
            self.last_event = v;
            self.version = self.version.max(v);
        }
        if let Some(action) = params["action"].as_str() {
            self.command(env, action);
        }
        if version.is_some() || self.book().rev() != before {
            self.acknowledge(env, version);
        }
    }

    fn widget(&mut self, env: &mut Env, name: Option<&str>, method: &str, params: &Value) {
        let Some(name) = name else {
            return;
        };
        let Some(key) = self
            .native
            .iter()
            .find(|(_, n)| n.events.contains_key(name))
            .map(|(k, _)| k.clone())
        else {
            return;
        };
        let target = self.native[&key].events[name].clone();
        let model = match target {
            Target::Card(card) => {
                if method == "winc/click" {
                    crate::server::open_browser(env, &card);
                }
                return;
            }
            Target::Model(model) => model,
        };
        let property = params["property"].as_str();
        let mut event = if method == "winc/click" {
            "click"
        } else {
            "change"
        };
        if matches!(property, Some("playing" | "repeat")) {
            event = property.unwrap_or(event);
        }
        if method == "winc/input"
            && let Some(native) = self.native.get_mut(&key)
        {
            native.inputs.insert(
                name.to_owned(),
                params["value"].as_str().unwrap_or_default().to_owned(),
            );
        }
        let Self { session, doc, .. } = self;
        let changed = session.widget_event(&doc.book, &model, event, &params["value"]);
        if matches!(
            self.session.widgets.kind(&model).as_deref(),
            Some("Tab" | "Accordion")
        ) {
            self.expose(env, &key);
        }
        self.changed(changed);
    }

    // 命令

    pub fn command(&mut self, env: &mut Env, action: &str) {
        match action {
            "prevPage" if self.start > 0 => {
                let start = self.start;
                if self.show(env, start, false, true, None).is_err() {
                    env.page_too_large();
                }
            }
            "nextPage" | "nextPageEnd" if self.end() < self.book().cells.len() => {
                let end = self.end();
                let key = self.book().cells[end].key.clone();
                self.show_or_fail(env, end, false, Some(end));
                self.go(key, false);
            }
            "jump" => self.begin_jump(env),
            "undo" => {
                let last = self.removed.pop();
                self.restore(env, last);
            }
            "add" | "addMarkdown" => {
                let kind = if action == "add" { "code" } else { "markdown" };
                let at = self.book().cells.len();
                if let Ok(new) = self.book_mut().insert_cell(at, kind, "") {
                    if kind == "markdown" {
                        self.editing.insert(new.clone());
                    }
                    let start = self.start;
                    self.show_or_fail(env, start, false, Some(at));
                    self.go(new, true);
                }
            }
            "clear-all" => {
                if self.has_queue() || !self.session.running.is_empty() {
                    return;
                }
                self.clear(env, None);
            }
            "interrupt" => {
                if self.state != "busy" && !self.has_queue() {
                    return;
                }
                self.stop_queue(env);
                self.cancel_input(env);
                if let Some(kernel) = self.session.kernel.as_mut() {
                    kernel.interrupt();
                }
            }
            "restart" => {
                self.stop_queue(env);
                let previous = self.job;
                if let Some(job) = previous {
                    self.cancel_job(env, job);
                }
                self.job = Some(self.new_job(env, JobKind::Restart, previous));
            }
            "choose" => {
                if self
                    .job
                    .is_some_and(|j| self.jobs.iter().any(|x| x.id == j))
                {
                    env.notice("waiting");
                } else {
                    self.job = Some(self.new_job(env, JobKind::Choose, None));
                }
            }
            "run-all" => {
                for key in std::mem::take(&mut self.editing) {
                    if self.visible.contains(&key) {
                        self.replace(env, &key);
                    }
                }
                let cells: Vec<(String, String)> = self
                    .book()
                    .cells
                    .iter()
                    .filter(|c| c.kind == "code")
                    .map(|c| (c.key.clone(), c.source.clone()))
                    .collect();
                self.run(env, &cells, false, true);
            }
            _ => {}
        }
    }

    fn forget_region(&mut self, key: &str) {
        self.submitted.remove(key);
        self.heights.remove(key);
        self.asked.remove(key);
        self.growing.remove(key);
        self.opening.remove(key);
        self.grown.remove(key);
    }

    /// 取下单元格的实时状态，和内容一起留给撤销。
    fn keep(&mut self, cell: Cell) -> Kept {
        let kept = Kept {
            collector: self.session.detach(&cell.key),
            height: self.heights.get(&cell.key).copied(),
            submitted: (self.submitted.get(&cell.key).cloned())
                .or_else(|| (!cell.outputs.is_empty()).then(|| cell.source.clone())),
            cell,
        };
        self.forget_region(&kept.cell.key);
        kept
    }

    /// 清除一个或所有单元格的输出，内容可以撤销。
    fn clear(&mut self, env: &mut Env, only: Option<&str>) {
        let cells: Vec<Cell> = self
            .book()
            .cells
            .iter()
            .filter(|c| only.is_none_or(|key| c.key == key) && c.kind == "code")
            .cloned()
            .collect();
        self.confirmation = None;
        self.book_mut().clear_outputs(only);
        let mut keys = BTreeSet::new();
        let mut removed = Vec::new();
        for cell in cells {
            keys.insert(cell.key.clone());
            self.groups.remove(&cell.key);
            self.times.remove(&cell.key);
            let kept = self.keep(cell);
            if !kept.cell.outputs.is_empty() || !kept.cell.execution_count.is_null() {
                removed.push(kept);
            } else {
                self.session.release(kept.collector);
            }
        }
        if !removed.is_empty() {
            self.removed.push(Removed::Outputs(removed));
        }
        self.redraw(env, keys);
    }

    /// 放回删除的单元格或清除的输出。
    fn restore(&mut self, env: &mut Env, item: Option<Removed>) {
        match item {
            Some(Removed::Cell(index, kept)) => {
                self.confirmation = None;
                let index = index.min(self.book().cells.len());
                let key = kept.cell.key.clone();
                let hidden = kept.cell.kind == "code" && kept.cell.source_hidden();
                let _ = self.book_mut().restore_cell(index, kept.cell.clone());
                self.attach(*kept);
                if hidden {
                    self.folded.insert(key.clone());
                }
                let start = self.start;
                self.show_or_fail(env, start, false, Some(index));
                self.go(key, false);
            }
            Some(Removed::Outputs(cells)) => {
                let blank = |c: &Cell| c.outputs.is_empty() && c.execution_count.is_null();
                let mut keys = BTreeSet::new();
                for kept in cells {
                    let key = kept.cell.key.clone();
                    match self.book().cell(&key) {
                        // 清除之后又运行过的单元格保持现状。
                        Some(now) if blank(now) && !self.session.running.contains(&key) => {
                            self.book_mut().restore_outputs(&kept.cell);
                            self.attach(kept);
                            keys.insert(key);
                        }
                        Some(_) => self.session.release(kept.collector),
                        // 单元格随后被删除，输出放回留给撤销的那一份。
                        None => {
                            let later = self.removed.iter_mut().find_map(|item| match item {
                                Removed::Cell(_, later) if later.cell.key == key => Some(later),
                                _ => None,
                            });
                            let unused = match later {
                                Some(later) if blank(&later.cell) => {
                                    later.cell.copy_outputs(&kept.cell);
                                    later.height = kept.height;
                                    later.submitted = kept.submitted;
                                    std::mem::replace(&mut later.collector, kept.collector)
                                }
                                _ => kept.collector,
                            };
                            self.session.release(unused);
                        }
                    }
                }
                self.redraw(env, keys);
            }
            None => {}
        }
    }

    fn attach(&mut self, kept: Kept) {
        let key = kept.cell.key;
        if let Some(id) = kept.collector {
            let Self { session, doc, .. } = self;
            session.attach(&mut doc.book, &key, id);
        }
        if let Some(height) = kept.height {
            self.heights.insert(key.clone(), height);
        }
        if let Some(source) = kept.submitted {
            self.submitted.insert(key, source);
        }
    }

    fn redraw(&mut self, env: &mut Env, mut keys: BTreeSet<String>) {
        keys.retain(|key| self.visible.contains(key));
        self.refresh(env, &keys);
        self.update(env, "footer", self.footer());
    }

    pub fn show_or_fail(
        &mut self,
        env: &mut Env,
        start: usize,
        backwards: bool,
        focus: Option<usize>,
    ) {
        if self.show(env, start, false, backwards, focus).is_err() {
            env.page_too_large();
        }
    }

    /// 修改单元格的类型，会丢失输出或附件时先询问。
    fn convert(&mut self, env: &mut Env, key: &str, kind: &str, confirmed: bool) {
        let Some(cell) = self.book().cell(key) else {
            return;
        };
        let index = self.book().index(key).unwrap_or(0);
        let lossy = !cell.outputs.is_empty()
            || (kind == "code" && cell.attachments.as_ref().is_some_and(|a| !a.is_empty()));
        if self.session.running.contains(key) {
            env.notice("waiting");
            self.replace(env, key);
        } else if !confirmed && lossy {
            self.serial += 1;
            self.confirmation = Some((key.to_owned(), kind.to_owned(), self.serial));
            let start = self.start;
            self.show_or_fail(env, start, false, Some(index));
        } else {
            self.confirmation = None;
            self.session.forget(key);
            self.forget_region(key);
            self.book_mut().set_source_hidden(key, false);
            let _ = self.book_mut().set_kind(key, kind);
            self.editing.insert(key.to_owned());
            self.folded.remove(key);
            let start = self.start;
            self.show_or_fail(env, start, false, Some(index));
        }
    }

    pub fn cell_event(
        &mut self,
        env: &mut Env,
        action: &str,
        key: &str,
        method: &str,
        value: &Value,
    ) {
        let Some(index) = self.book().index(key) else {
            return;
        };
        if action == "menu" && method == "winc/change" {
            let Some((_, actions)) = self.menus.get(key).cloned() else {
                return;
            };
            if let Some(n) = value
                .as_i64()
                .filter(|n| *n >= 0 && (*n as usize) < actions.len())
            {
                self.cell_event(env, actions[n as usize], key, "winc/click", &Value::Null);
            }
        } else if action == "src" && matches!(method, "winc/input" | "winc/submit") {
            let Some(value) = value.as_str() else {
                return;
            };
            if method == "winc/input"
                && self.visible.contains(key)
                && self.selected.as_deref() != Some(key)
            {
                self.advance(env, index);
            }
            let Some(cell) = self.book().cell(key) else {
                return;
            };
            let kind = cell.kind.clone();
            let cell_source = cell.source.clone();
            let saved = !cell.outputs.is_empty();
            let mut value = value.to_owned();
            if value != editor_source(&cell_source) {
                if cell_source.contains("\r\n") && !cell_source.replace("\r\n", "").contains('\n') {
                    value = value.replace('\n', "\r\n");
                }
                if saved && !self.submitted.contains_key(key) {
                    self.submitted.insert(key.to_owned(), cell_source.clone());
                }
                let submitted = self.submitted.get(key).cloned();
                let changed = Some(&cell_source) != submitted.as_ref();
                self.book_mut().set_source(key, &value);
                self.sync_documents(env, Some(key));
                if let Some(submitted) = submitted
                    && changed != (value != submitted)
                {
                    self.refresh(env, &BTreeSet::from([key.to_owned()]));
                }
            }
            if method == "winc/submit" {
                if kind == "code" {
                    let source = self
                        .book()
                        .cell(key)
                        .map(|c| c.source.clone())
                        .unwrap_or_default();
                    self.run(env, &[(key.to_owned(), source)], true, false);
                } else if kind == "markdown" {
                    self.editing.remove(key);
                    self.replace(env, key);
                    let next = self.following(index);
                    if let Some(cell) = self.book().cells.get(next) {
                        let key = cell.key.clone();
                        self.advance(env, next);
                        self.go(key, true);
                    }
                }
            }
        } else if method == "winc/click" {
            self.click_action(env, action, key, index);
        }
    }

    fn click_action(&mut self, env: &mut Env, action: &str, key: &str, index: usize) {
        // 图片热点不会触发控件焦点事件。
        if matches!(action, "run" | "edit" | "preview" | "taller" | "shorter") {
            self.advance(env, index);
        }
        match action {
            "confirm" | "cancel" => {
                if let Some((k, kind, _)) = self.confirmation.clone()
                    && k == key
                {
                    self.confirmation = None;
                    if action == "confirm" {
                        self.convert(env, key, &kind, true);
                    } else {
                        self.replace(env, key);
                    }
                }
            }
            "taller" | "shorter" => self.resize(env, key, action == "taller"),
            "toCode" => self.convert(env, key, "code", false),
            "toMarkdown" => self.convert(env, key, "markdown", false),
            "toRaw" => self.convert(env, key, "raw", false),
            "run" if self.session.running.contains(key) => self.command(env, "interrupt"),
            "run" => {
                let source = self
                    .book()
                    .cell(key)
                    .map(|c| c.source.clone())
                    .unwrap_or_default();
                self.run(env, &[(key.to_owned(), source)], false, false);
            }
            "runAbove" | "runBelow" => {
                // 和 Jupyter 一致：运行下方包含本格，运行上方不含。
                let side = if action == "runAbove" {
                    &self.book().cells[..index]
                } else {
                    &self.book().cells[index..]
                };
                let cells: Vec<(String, String)> = side
                    .iter()
                    .filter(|c| c.kind == "code")
                    .map(|c| (c.key.clone(), c.source.clone()))
                    .collect();
                self.run(env, &cells, false, true);
            }
            "edit" | "preview" => {
                if action == "edit" {
                    self.editing.insert(key.to_owned());
                } else {
                    self.editing.remove(key);
                }
                self.replace(env, key);
                if action == "edit" {
                    self.go(key.to_owned(), true);
                }
            }
            "foldCode" | "unfoldCode" => {
                let folded = action == "foldCode";
                self.fold_code(env, key, folded);
                self.sync_documents(env, None);
                if !folded {
                    self.go(key.to_owned(), true);
                }
            }
            "copy" => {
                let outputs: Vec<Value> = {
                    let Self { session, doc, .. } = self;
                    session
                        .outputs(&doc.book, key)
                        .iter()
                        .filter(|o| o.is_object())
                        .cloned()
                        .collect()
                };
                self.begin_copy(env, outputs);
            }
            "showText" | "foldText" => {
                if action == "showText" {
                    self.expanded.insert(key.to_owned());
                } else {
                    self.expanded.remove(key);
                }
                self.refresh(env, &BTreeSet::from([key.to_owned()]));
            }
            "load" | "hide" | "older" | "newer" | "clear" => {
                if action == "clear" {
                    if self.is_queued(key) || self.session.running.contains(key) {
                        return;
                    }
                    self.clear(env, Some(key));
                    return;
                }
                match action {
                    "hide" => {
                        self.groups.insert(key.to_owned(), -1);
                    }
                    "older" | "newer" => self.turn(key, action == "newer"),
                    _ => {
                        self.groups.remove(key);
                    }
                }
                self.refresh(env, &BTreeSet::from([key.to_owned()]));
            }
            "before" | "after" | "afterMarkdown" => {
                let target = if action == "before" { index } else { index + 1 };
                self.confirmation = None;
                let kind = if action == "afterMarkdown" {
                    "markdown"
                } else {
                    "code"
                };
                if let Ok(new) = self.book_mut().insert_cell(target, kind, "") {
                    if kind == "markdown" {
                        self.editing.insert(new.clone());
                    }
                    let start = self.start;
                    self.show_or_fail(env, start, false, Some(target));
                    self.go(new, true);
                }
            }
            "undoDelete" | "undoClear" => {
                let at = self.removed.iter().rposition(|item| match item {
                    Removed::Cell(..) => action == "undoDelete",
                    Removed::Outputs(cells) => {
                        action == "undoClear" && cells.iter().any(|c| c.cell.key == key)
                    }
                });
                let item = at.map(|at| self.removed.remove(at));
                self.restore(env, item);
            }
            "delete" => {
                if self.session.running.contains(key) {
                    env.notice("waiting");
                    return;
                }
                self.confirmation = None;
                if let Some(cell) = self.book_mut().delete_cell(key) {
                    let kept = self.keep(cell);
                    self.removed.push(Removed::Cell(index, Box::new(kept)));
                }
                self.editing.remove(key);
                self.folded.remove(key);
                self.groups.remove(key);
                let start = self.start;
                let last = self.book().cells.len().saturating_sub(1);
                self.show_or_fail(env, start, false, Some(index.min(last)));
            }
            "up" | "down" => {
                let target = if action == "down" {
                    index + 1
                } else {
                    index.wrapping_sub(1)
                };
                if target < self.book().cells.len() {
                    self.confirmation = None;
                    let _ = self.book_mut().move_cell(key, target);
                    let start = self.start.min(target);
                    self.show_or_fail(env, start, false, Some(target));
                }
            }
            _ => {}
        }
    }

    fn begin_copy(&mut self, env: &mut Env, outputs: Vec<Value>) {
        let tab = self.tab;
        let events = env.events.clone();
        std::thread::spawn(move || {
            let result = match output_text(&outputs) {
                None => "noText",
                Some(text) => copy_to_clipboard(&text),
            };
            if let Some(events) = events {
                let _ = events.send(Event::Copied { tab, result });
            }
        });
    }

    pub fn copied(&mut self, env: &Env, result: &str) {
        if !self.closed {
            let level = if result == "copied" { "info" } else { "error" };
            env.send(
                "winc/notify",
                json!({"level": level, "message": tr(result)}),
            );
        }
    }

    // 向 Winc 询问

    fn begin_jump(&mut self, env: &mut Env) {
        let id = env.request(
            "winc/showInput",
            json!({"title": tr("jump"), "placeholder": format!("1–{}", self.book().cells.len())}),
            Cont::Jump(self.tab),
        );
        self.jumping = Some(id);
    }

    pub fn jump_answer(&mut self, env: &mut Env, id: u64, answer: Answer) {
        if self.jumping != Some(id) {
            return;
        }
        self.jumping = None;
        match answer {
            Answer::Ok(reply) => {
                let value = reply["value"].as_str().unwrap_or_default();
                let total = self.book().cells.len();
                if !value.is_empty()
                    && value.chars().all(|c| c.is_ascii_digit())
                    && value.len() < 10
                    && let Ok(n) = value.parse::<usize>()
                {
                    let n = n.clamp(1, total.max(1));
                    self.show_or_fail(env, n - 1, false, Some(n - 1));
                    if let Some(cell) = self.book().cells.get(n - 1) {
                        self.go(cell.key.clone(), false);
                    }
                }
            }
            Answer::Failure(-32008) => env.notice("pickerBusy"),
            _ => self.fail(env),
        }
    }

    // 放置光标

    fn begin_navigation(&mut self, env: &mut Env, target: Reveal) {
        if !self.visible.contains(&target.key) {
            return;
        }
        let mut params = json!({"page": "notebook", "tab": self.tab});
        params["id"] = json!(self.name(&target.key, "cell"));
        let id = env.request("winc/reveal", params, Cont::Navigate(self.tab));
        self.navigating = Some(Navigation {
            target,
            step: NavStep::Reveal(id),
        });
    }

    /// 发送进行中目标的聚焦请求，仍适用时发送，否则结束该目标。
    fn navigation_step(&mut self, env: &mut Env, after_reveal: bool) {
        let Some(nav) = self.navigating.take() else {
            return;
        };
        if !after_reveal {
            return;
        }
        let asked = (self.question.as_ref())
            .filter(|q| q.key == nav.target.key)
            .map(|q| q.name.clone());
        let editor = asked.or_else(|| {
            let name = self.name(&nav.target.key, "src");
            self.actions.contains_key(&name).then_some(name)
        });
        if nav.target.focus
            && let Some(editor) = editor
        {
            let params = json!({"page": "notebook", "tab": self.tab, "id": editor, "at": "end"});
            let id = env.request("winc/focus", params, Cont::Navigate(self.tab));
            self.navigating = Some(Navigation {
                target: nav.target,
                step: NavStep::Focus(id),
            });
        }
    }

    pub fn navigation_answer(&mut self, env: &mut Env, id: u64, answer: Answer) {
        let Some(nav) = &self.navigating else {
            return;
        };
        let expected = match nav.step {
            NavStep::Reveal(r) | NavStep::Focus(r) => r,
        };
        if expected != id {
            return;
        }
        // 切换到其他标签页或正在用输入法组字时，焦点保持不变。
        let failed = match answer {
            Answer::Ok(_) | Answer::Failure(-32010) => false,
            Answer::Failure(_) | Answer::Timeout => true,
        };
        let was_reveal = matches!(nav.step, NavStep::Reveal(_));
        if failed {
            self.navigating = None;
            self.fail(env);
            return;
        }
        self.navigation_step(env, was_reveal);
    }

    // 内核

    /// 确保有内核在运行。能立即确定时返回 `Some(ok)`，任务需要等待内核时返回 `None`。
    fn ensure_kernel(&mut self, env: &mut Env, restart: bool) -> Option<bool> {
        if self.session.kernel.is_some() && self.state != "dead" && !restart {
            return Some(true);
        }
        self.preparing = true;
        self.status(env, if restart { "restarting" } else { "starting" });
        if restart && self.session.kernel.is_some() {
            let failed = match self.session.kernel.as_mut().map(Kernel::restart) {
                Some(Ok(ids)) => ids,
                _ => {
                    return Some(self.ensure_failed(env));
                }
            };
            for id in failed {
                self.execution_done(env, &id, Err(Died));
            }
            self.set_ensure_step(Step::Restarting, restart);
            return None;
        }
        if self.session.kernel.is_some() {
            let changed = self.session.shutdown();
            self.changed(changed);
        }
        if self.location.host().is_some() && !self.kernel.starts_with(LOCAL) {
            if !self.found.contains_key(&self.kernel) {
                let serial = self.find(env);
                self.set_ensure_step(Step::Finding(serial), restart);
                return None;
            }
            return self.launch(env, restart);
        }
        let name = self.kernel.trim_start_matches(LOCAL).to_owned();
        self.list_kernels();
        if !self.specs.contains_key(&self.kernel) {
            self.preparing = false;
            self.status(env, "dead");
            env.notice(if name == "python3" {
                "pythonMissing"
            } else {
                "missing"
            });
            return Some(false);
        }
        self.launch(env, restart)
    }

    /// 启动列表中的所选内核。
    fn launch(&mut self, env: &mut Env, restart: bool) -> Option<bool> {
        let host = self
            .location
            .host()
            .filter(|_| !self.kernel.starts_with(LOCAL));
        let (spec, remote) = match host {
            Some(host) => (
                self.found.get(&self.kernel).cloned(),
                Some((host.to_owned(), self.location.remote_folder())),
            ),
            None => {
                let name = self.kernel.trim_start_matches(LOCAL);
                (
                    spec::find_all_for(self.session.path.as_deref()).remove(name),
                    None,
                )
            }
        };
        let Some(spec) = spec else {
            return Some(self.ensure_failed(env));
        };
        let cwd = self.session.path.clone();
        env.kernel_serial += 1;
        self.kernel_serial = env.kernel_serial;
        let launch = Launch { spec, cwd, remote };
        let transport = (env.spawn_kernel)(self.tab, self.kernel_serial, launch);
        self.session.kernel = Some(Kernel::new(transport));
        self.set_ensure_step(Step::Starting, restart);
        None
    }

    /// 更新可选的内核。notebook 在主机上时，主机的内核来自最近一次查找，本机的内核另外标明。
    fn list_kernels(&mut self) {
        self.specs = spec::list_for(self.session.path.as_deref());
        if self.location.host().is_none() {
            return;
        }
        let local = std::mem::take(&mut self.specs);
        self.specs = spec::infos(&self.found);
        for (name, mut info) in local {
            info.display_name = trf("localKernel", &[("kernel", &info.display_name)]);
            self.specs.insert(format!("{LOCAL}{name}"), info);
        }
    }

    /// 在后台查找主机上的内核。返回这次查找的序号。
    fn find(&mut self, env: &Env) -> u64 {
        self.find_serial += 1;
        let (tab, epoch, serial) = (self.tab, self.epoch, self.find_serial);
        let host = self.location.host().unwrap_or_default().to_owned();
        let dir = self.location.remote_folder();
        if let Some(events) = env.events.clone() {
            std::thread::spawn(move || {
                let result = remote::find(&host, &dir);
                let _ = events.send(Event::Found {
                    tab,
                    epoch,
                    serial,
                    result,
                });
            });
        }
        serial
    }

    /// 主机上的内核已查找完毕。
    pub fn kernels_found(
        &mut self,
        env: &mut Env,
        epoch: u64,
        serial: u64,
        result: Result<BTreeMap<String, Spec>, String>,
    ) {
        if epoch != self.epoch || serial != self.find_serial {
            return;
        }
        let Some((job, choosing)) = self.jobs.iter().find_map(|j| match &j.phase {
            Phase::Finding(s) if *s == serial => Some((j.id, true)),
            Phase::Ensure(Ensure {
                step: Step::Finding(s),
                ..
            }) if *s == serial => Some((j.id, false)),
            _ => None,
        }) else {
            return;
        };
        let host = self.location.host().unwrap_or_default().to_owned();
        let error = result.as_ref().err().cloned();
        self.found = result.unwrap_or_default();
        self.list_kernels();
        if let Some(error) = &error {
            let error = crate::util::clip(error, 300);
            env.say("hostError", &[("host", &host), ("error", &error)]);
        }
        if choosing {
            self.pick_kernel(env, job);
            return;
        }
        if error.is_none() && !self.found.contains_key(&self.kernel) && self.is_python() {
            // 主机上没有同名的内核时，使用项目中的环境，其次是其他 Python 环境。
            let python = |spec: &&Spec| spec.language.eq_ignore_ascii_case("python");
            let mut others: Vec<&String> = self
                .found
                .values()
                .filter(python)
                .map(|spec| &spec.name)
                .collect();
            others.sort_by_key(|name| !name.starts_with("py-venv-"));
            if let Some(name) = others.first() {
                self.kernel = (*name).clone();
                self.language = "python".to_owned();
            }
        }
        if self.found.contains_key(&self.kernel) {
            if let Some(ok) = self.launch(env, false) {
                self.ensure_done(env, job, ok);
            }
            return;
        }
        self.preparing = false;
        self.status(env, "dead");
        if error.is_none() {
            if self.is_python() {
                env.say(
                    "hostNone",
                    &[("host", &host), ("command", tr("installCommand"))],
                );
            } else {
                env.notice("missing");
            }
        }
        self.ensure_done(env, job, false);
    }

    pub fn is_python(&self) -> bool {
        (self.specs.get(&self.kernel))
            .map_or(&self.language, |info| &info.language)
            .eq_ignore_ascii_case("python")
    }

    fn set_ensure_step(&mut self, step: Step, restart: bool) {
        let Some(id) = self.job else {
            return;
        };
        if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
            job.phase = Phase::Ensure(Ensure { restart, step });
        }
    }

    /// 内核无法启动。返回 false。
    fn ensure_failed(&mut self, env: &mut Env) -> bool {
        self.preparing = false;
        self.status(env, "dead");
        if let Some(host) = self.location.host()
            && !self.kernel.starts_with(LOCAL)
        {
            env.say("hostFailed", &[("host", host)]);
            // 主机上的内核可能有变化，下次重新查找。
            self.found.clear();
        } else if self
            .specs
            .get(&self.kernel)
            .is_none_or(|info| info.language.eq_ignore_ascii_case("python"))
        {
            env.notice("unavailable");
        } else {
            env.say("startFailed", &[("kernel", self.kernel_title())]);
        }
        false
    }

    /// 内核在任务等待的启动或重启之后作出了应答。
    fn kernel_ready(&mut self, env: &mut Env, job: u64, restart: bool) {
        if restart {
            self.keep_partial();
            let changed = self.session.reset_live();
            self.changed(changed);
        }
        let is_python = self
            .specs
            .get(&self.kernel)
            .is_some_and(|s| s.language == "python");
        let message = if is_python {
            self.session.kernel.as_mut().map(|k| {
                let expressions = json!({"python": setup::INTERPRETER});
                k.execute(&setup::code(), true, false, false, expressions)
            })
        } else {
            None
        };
        match message {
            Some(Ok(id)) => {
                if let Some(j) = self.jobs.iter_mut().find(|j| j.id == job) {
                    j.phase = Phase::Ensure(Ensure {
                        restart,
                        step: Step::Setup(id),
                    });
                }
            }
            Some(Err(_)) => {
                let ok = self.ensure_failed(env);
                self.ensure_done(env, job, ok);
            }
            None => self.ensure_finished(env, job),
        }
    }

    fn ensure_finished(&mut self, env: &mut Env, job: u64) {
        self.preparing = false;
        self.status(env, "idle");
        self.sync_documents(env, None);
        self.ensure_done(env, job, true);
    }

    /// 任务的内核工作已结束，任务继续。
    fn ensure_done(&mut self, env: &mut Env, job: u64, ok: bool) {
        let kind = self
            .jobs
            .iter()
            .find(|j| j.id == job)
            .map(|j| matches!(j.kind, JobKind::Execute(_)));
        match kind {
            Some(true) => {
                if ok {
                    self.run_next(env, job);
                } else {
                    self.finish_execute(env, job);
                }
            }
            Some(false) => self.finish_job(env, job),
            None => {}
        }
    }

    /// 此页面内核的一个事件。
    pub fn kernel_event(&mut self, env: &mut Env, serial: u64, event: kernel::Event) {
        if serial != self.kernel_serial || self.session.kernel.is_none() {
            return;
        }
        match event {
            kernel::Event::Iopub(msg) => self.iopub(env, &msg),
            kernel::Event::Shell(msg) => {
                let done = self
                    .session
                    .kernel
                    .as_mut()
                    .and_then(|k| k.shell_reply(&msg));
                if let Some((id, reply)) = done {
                    self.execution_done(env, &id, Ok(reply));
                }
            }
            kernel::Event::Stdin(msg) => {
                if msg.msg_type == "input_request" {
                    self.cancel_input(env);
                    let prompt = crate::util::show(&msg.content["prompt"]);
                    let prompt = if msg.content.get("prompt").is_none() {
                        String::new()
                    } else {
                        prompt
                    };
                    let password = crate::util::truthy(&msg.content["password"]);
                    self.ask(env, &prompt, password);
                }
            }
            kernel::Event::Ready => self.ready(env),
            kernel::Event::Failed(reason) => {
                eprintln!("{}: {reason}", tr("unavailable"));
                self.kernel_failed(env);
            }
            kernel::Event::Dead => {
                let Some(kernel) = self.session.kernel.as_mut() else {
                    return;
                };
                if kernel.is_locked() || kernel.is_closed() {
                    return;
                }
                let failed = kernel.mark_dead();
                self.cancel_input(env);
                self.kernel_status(env, "dead");
                for id in failed {
                    self.execution_done(env, &id, Err(Died));
                }
            }
        }
    }

    fn ready(&mut self, env: &mut Env) {
        let waiting = self.jobs.iter().find_map(|j| match &j.phase {
            Phase::Ensure(Ensure {
                restart,
                step: Step::Starting | Step::Restarting,
            }) => Some((j.id, *restart)),
            _ => None,
        });
        if let Some(kernel) = self.session.kernel.as_mut() {
            kernel.ready();
        }
        if let Some((job, restart)) = waiting {
            self.kernel_ready(env, job, restart);
        }
    }

    fn kernel_failed(&mut self, env: &mut Env) {
        let waiting = self.jobs.iter().find_map(|j| match &j.phase {
            Phase::Ensure(Ensure {
                step: Step::Starting | Step::Restarting,
                ..
            }) => Some(j.id),
            _ => None,
        });
        let failed = self
            .session
            .kernel
            .as_mut()
            .map(Kernel::mark_dead)
            .unwrap_or_default();
        for id in failed {
            self.execution_done(env, &id, Err(Died));
        }
        if let Some(job) = waiting {
            let ok = self.ensure_failed(env);
            self.ensure_done(env, job, ok);
        }
    }

    fn iopub(&mut self, env: &mut Env, msg: &Msg) {
        let state = (msg.msg_type == "status")
            .then(|| msg.content["execution_state"].as_str().map(str::to_owned))
            .flatten();
        if let Some(state) = &state
            && self
                .session
                .kernel
                .as_mut()
                .is_some_and(|k| k.report(state))
        {
            self.kernel_status(env, state);
        }
        let changed = {
            let Self { session, doc, .. } = self;
            session.iopub(&mut doc.book, msg)
        };
        if !changed.is_empty() {
            for key in &changed {
                if !self.session.running.contains(key) && !self.grown.contains(key) {
                    self.opening.insert(key.clone());
                }
            }
            self.changed(changed);
        }
        if state.as_deref() == Some("idle")
            && let Some(parent) = &msg.parent_id
            && let Some(key) = self.session.end_callback(parent)
        {
            self.changed(BTreeSet::from([key]));
        }
        if state.as_deref() == Some("idle")
            && let Some(parent) = &msg.parent_id
            && let Some((id, reply)) = self.session.kernel.as_mut().and_then(|k| k.idle(parent))
        {
            self.execution_done(env, &id, Ok(reply));
        }
    }

    /// 一次执行以应答结束，或因内核消失而结束。
    fn execution_done(&mut self, env: &mut Env, msg_id: &str, result: Result<Value, Died>) {
        let Some(job) = self.jobs.iter().find_map(|j| match &j.phase {
            Phase::Run { msg_id: m, .. } if m == msg_id => Some(j.id),
            Phase::Ensure(Ensure {
                step: Step::Setup(m),
                ..
            }) if m == msg_id => Some(j.id),
            _ => None,
        }) else {
            return;
        };
        let is_setup = matches!(
            self.jobs.iter().find(|j| j.id == job).map(|j| &j.phase),
            Some(Phase::Ensure(_))
        );
        if is_setup {
            match result {
                Ok(reply) => {
                    if reply["status"] != "ok" {
                        eprintln!("setup: {}", reply["evalue"]);
                    }
                    // 本机内核的解释器不在 notebook 所在的主机上。
                    let elsewhere =
                        self.location.host().is_some() && self.kernel.starts_with(LOCAL);
                    self.python = variables::decode(&reply, "python")
                        .filter(|_| !elsewhere)
                        .and_then(|path| path.as_str().map(str::to_owned));
                    self.ensure_finished(env, job);
                }
                Err(Died) => {
                    let ok = self.ensure_failed(env);
                    self.ensure_done(env, job, ok);
                }
            }
            return;
        }
        let Some(Phase::Run { key, collector, .. }) = self
            .jobs
            .iter_mut()
            .find(|j| j.id == job)
            .map(|j| std::mem::replace(&mut j.phase, Phase::Scheduled))
        else {
            return;
        };
        if self.question.as_ref().is_some_and(|q| q.key == key) {
            self.cancel_input(env);
        }
        if let Some((start, spent)) = self.times.get_mut(&key) {
            *spent = start.elapsed();
        }
        match result {
            Ok(reply) => {
                let Self { session, doc, .. } = self;
                let current = session.finish_run(&mut doc.book, &key, collector, &reply);
                if current {
                    self.changed(BTreeSet::from([key.clone()]));
                }
                self.run_replied(env, job, &key, Some(reply));
            }
            Err(Died) => {
                if self.session.collector_id(&key) == Some(collector) {
                    self.abandon(key, collector);
                }
                if self.state != "dead" {
                    self.kernel_status(env, "dead");
                }
                self.finish_execute(env, job);
            }
        }
    }

    // 队列

    pub fn stop_queue(&mut self, env: &mut Env) {
        self.cancel_input(env);
        if self.queue.is_some() {
            let visible: BTreeSet<String> = self
                .queued()
                .into_iter()
                .filter(|k| self.visible.contains(k))
                .collect();
            self.pending.extend(visible);
            self.queue = None;
            self.flush(env);
        }
    }

    /// 把单元格加入执行队列。
    pub fn run(&mut self, env: &mut Env, cells: &[(String, String)], advance: bool, run_all: bool) {
        if cells.is_empty() {
            return;
        }
        if self.queue.is_none() {
            let previous = self.job.filter(|j| self.jobs.iter().any(|x| x.id == *j));
            self.queue_serial += 1;
            self.queue = Some(RunQueue::default());
            let id = self.new_job(env, JobKind::Execute(self.queue_serial), previous);
            self.job = Some(id);
        }
        let added = self
            .queue
            .as_mut()
            .map(|q| q.append(cells, run_all))
            .unwrap_or_default();
        if advance {
            let last = &cells[cells.len() - 1].0;
            let target = self.book().index(last).map_or(0, |i| self.following(i));
            if target == self.book().cells.len() {
                let _ = self.book_mut().insert_cell(target, "code", "");
            }
            self.advance(env, target);
            if let Some(cell) = self.book().cells.get(target) {
                self.go(cell.key.clone(), true);
            }
        }
        self.prompts(env, &added);
        let refresh: Vec<String> = added
            .iter()
            .filter(|k| self.visible.contains(k))
            .cloned()
            .collect();
        for key in refresh {
            self.refresh_menu(env, &key);
        }
    }

    // 任务

    fn new_job(&mut self, _env: &mut Env, kind: JobKind, previous: Option<u64>) -> u64 {
        self.job_serial += 1;
        let id = self.job_serial;
        self.jobs.push(Job {
            id,
            kind,
            previous,
            phase: Phase::Scheduled,
        });
        id
    }

    /// 执行任务所处理的队列。
    fn queue_of(&self, id: u64) -> Option<u64> {
        self.jobs
            .iter()
            .find(|j| j.id == id)
            .and_then(|j| match j.kind {
                JobKind::Execute(q) => Some(q),
                _ => None,
            })
    }

    fn job_done(&self, id: u64) -> bool {
        !self.jobs.iter().any(|j| j.id == id)
    }

    fn begin_job(&mut self, env: &mut Env, id: u64) {
        let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) else {
            return;
        };
        let previous = job.previous;
        if let Some(prev) = previous.filter(|p| !self.job_done(*p)) {
            if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
                job.phase = Phase::Waiting(prev);
            }
            return;
        }
        self.start_job(env, id);
    }

    fn start_job(&mut self, env: &mut Env, id: u64) {
        let Some(kind) = self.jobs.iter().find(|j| j.id == id).map(|j| match j.kind {
            JobKind::Execute(q) => (0, q),
            JobKind::Restart => (1, 0),
            JobKind::Choose => (2, 0),
        }) else {
            return;
        };
        match kind {
            (0, queue) => {
                if self.queue.is_none() || self.queue_serial != queue {
                    self.finish_execute(env, id);
                    return;
                }
                match self.ensure_kernel(env, false) {
                    Some(true) => self.run_next(env, id),
                    Some(false) => self.finish_execute(env, id),
                    None => {}
                }
            }
            (1, _) => {
                if self.ensure_kernel(env, true).is_some() {
                    self.finish_job(env, id);
                }
            }
            _ => self.begin_choose(env, id),
        }
    }

    /// 移除一个任务，并让等待它的任务继续。
    fn finish_job(&mut self, env: &mut Env, id: u64) {
        self.jobs.retain(|j| j.id != id);
        let waiting: Vec<u64> = self
            .jobs
            .iter()
            .filter(|j| matches!(j.phase, Phase::Waiting(p) if p == id))
            .map(|j| j.id)
            .collect();
        for w in waiting {
            self.start_job(env, w);
        }
    }

    /// 像取消的任务那样停止一个任务，并停止它所等待的任务。
    pub fn cancel_job(&mut self, env: &mut Env, id: u64) {
        let Some(job) = self.jobs.iter().find(|j| j.id == id) else {
            return;
        };
        let queue = match job.kind {
            JobKind::Execute(q) => Some(q),
            _ => None,
        };
        match &job.phase {
            Phase::Scheduled => {
                self.jobs.retain(|j| j.id != id);
                return;
            }
            Phase::Waiting(prev) => {
                let prev = *prev;
                self.cancel_job(env, prev);
            }
            Phase::Run { key, collector, .. } => {
                let (key, collector) = (key.clone(), *collector);
                if self.session.collector_id(&key) == Some(collector) {
                    self.abandon(key, collector);
                }
            }
            Phase::Ensure(_) | Phase::Finding(_) => {
                self.preparing = false;
            }
            Phase::Pick { request, .. } => {
                let request = *request;
                env.withdraw(request);
                self.preparing = false;
            }
        }
        if queue.is_some() {
            self.finish_execute(env, id);
        } else {
            self.finish_job(env, id);
        }
    }

    /// 执行任务的结束。
    fn finish_execute(&mut self, env: &mut Env, id: u64) {
        let queue = self
            .jobs
            .iter()
            .find(|j| j.id == id)
            .and_then(|j| match j.kind {
                JobKind::Execute(q) => Some(q),
                _ => None,
            });
        if let Some(q) = queue
            && self.queue.is_some()
            && self.queue_serial == q
        {
            let visible: BTreeSet<String> = self
                .queued()
                .into_iter()
                .filter(|k| self.visible.contains(k))
                .collect();
            self.pending.extend(visible);
            self.queue = None;
        }
        self.flush(env);
        self.dirty(env, false);
        self.finish_job(env, id);
    }

    /// 取出队列中下一个已提交的单元格并发给内核。
    fn run_next(&mut self, env: &mut Env, id: u64) {
        let Some(q) = self.queue_of(id) else {
            return;
        };
        if self.queue.is_none() || self.queue_serial != q {
            self.finish_execute(env, id);
            return;
        }
        let Some((key, source)) = self.queue.as_mut().and_then(|queue| queue.jobs.pop_front())
        else {
            self.finish_execute(env, id);
            return;
        };
        // 等待期间删除或改变了类型的单元格不再执行。
        if self.book().cell(&key).is_none_or(|c| c.kind != "code") {
            if let Some(queue) = self.queue.as_mut() {
                queue.finish(&key);
            }
            self.run_next(env, id);
            return;
        }
        if self.groups.get(&key).is_some_and(|page| *page > 0) {
            self.groups.remove(&key);
        }
        self.expanded.remove(&key);
        let sent = self
            .session
            .kernel
            .as_mut()
            .map(|k| k.execute(&source, false, true, true, json!({})));
        match sent {
            Some(Ok(msg_id)) => {
                let edited = self.submitted.get(&key).is_some_and(|s| *s != source);
                if edited || !self.heights.contains_key(&key) {
                    self.growing.insert(key.clone());
                    self.grown.remove(&key);
                    self.asked.remove(&key);
                }
                self.opening.remove(&key);
                match self.submitted.insert(key.clone(), source.clone()) {
                    Some(before) => self.previous.insert(key.clone(), before),
                    None => self.previous.remove(&key),
                };
                let collector = self.session.bind(&key, &msg_id);
                let now = Instant::now();
                self.times.insert(key.clone(), (now, Duration::ZERO));
                self.clock_due = Some(now + SECOND);
                self.acknowledge(env, None);
                self.changed(BTreeSet::from([key.clone()]));
                if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
                    job.phase = Phase::Run {
                        key,
                        msg_id,
                        collector,
                    };
                }
            }
            _ => {
                // 内核已不在：单元格失去实时输出，队列结束。
                self.session.forget(&key);
                self.changed(BTreeSet::from([key]));
                if self.state != "dead" {
                    self.kernel_status(env, "dead");
                }
                self.finish_execute(env, id);
            }
        }
    }

    /// 单元格的应答到达。
    fn run_replied(&mut self, env: &mut Env, id: u64, key: &str, reply: Option<Value>) {
        let Some(q) = self.queue_of(id) else {
            return;
        };
        if let Some(queue) = self.queue.as_mut()
            && self.queue_serial == q
        {
            queue.finish(key);
        }
        if self.queue.is_none() || self.queue_serial != q {
            self.finish_execute(env, id);
            return;
        }
        let ok = reply.as_ref().is_some_and(|r| r["status"] == "ok");
        if !ok {
            let (run_all, left) = self
                .queue
                .as_ref()
                .map_or((false, 0), |queue| (queue.run_all, queue.jobs.len()));
            if run_all || left > 0 {
                let error = reply
                    .as_ref()
                    .and_then(|r| r["ename"].as_str())
                    .filter(|e| !e.is_empty())
                    .map_or_else(|| tr("failed").to_owned(), str::to_owned);
                self.failed(env, key, &error);
            }
            self.finish_execute(env, id);
            return;
        }
        self.run_next(env, id);
    }

    // 选择内核

    fn begin_choose(&mut self, env: &mut Env, id: u64) {
        if self.location.host().is_some() {
            let serial = self.find(env);
            if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
                job.phase = Phase::Finding(serial);
            }
            return;
        }
        self.list_kernels();
        self.pick_kernel(env, id);
    }

    fn pick_kernel(&mut self, env: &mut Env, id: u64) {
        let mut names: Vec<String> = self.specs.keys().cloned().collect();
        // 项目本地虚拟环境优先显示，其余按名称排序，主机上的 notebook 的本机内核在最后。
        names.sort_by_key(|k| (k.starts_with(LOCAL), !k.starts_with("py-venv-"), k.clone()));
        names.truncate(1000);
        if names.is_empty() {
            env.notice("noKernels");
            self.finish_job(env, id);
            return;
        }
        if self.specs.contains_key(&self.kernel) && !names.contains(&self.kernel) {
            let last = names.len() - 1;
            names[last] = self.kernel.clone();
        }
        let items: Vec<Value> = names
            .iter()
            .map(|k| {
                let info = &self.specs[k];
                json!({
                    "label": crate::util::clip(&info.display_name, 200),
                    "detail": crate::util::clip(&info.detail, 200)
                })
            })
            .collect();
        let mut params = json!({"title": tr("choose"), "items": items});
        if let Some(at) = names.iter().position(|n| *n == self.kernel) {
            params["selected"] = json!(at);
        }
        let request = env.request("winc/showPick", params, Cont::Pick(self.tab));
        if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
            job.phase = Phase::Pick { request, names };
        }
    }

    pub fn pick_answer(&mut self, env: &mut Env, request: u64, answer: Answer) {
        let Some((job, names)) = self.jobs.iter().find_map(|j| match &j.phase {
            Phase::Pick { request: r, names } if *r == request => Some((j.id, names.clone())),
            _ => None,
        }) else {
            return;
        };
        match answer {
            Answer::Ok(reply) => {
                let picked = reply["index"]
                    .as_u64()
                    .and_then(|i| names.get(i as usize))
                    .cloned();
                match (&reply["index"], picked) {
                    (Value::Null, _) => {}
                    (_, None) => env.notice("pickerFailed"),
                    (_, Some(name)) if name == self.kernel => {}
                    (_, Some(name)) => {
                        self.preparing = true;
                        let changed = self.session.shutdown();
                        self.changed(changed);
                        self.language = self
                            .specs
                            .get(&name)
                            .map(|s| s.language.clone())
                            .unwrap_or_default();
                        self.kernel = name;
                        self.python = None;
                        self.state = "off";
                        let start = self.start;
                        self.show_or_fail(env, start, false, None);
                    }
                }
            }
            Answer::Failure(-32008) => env.notice("pickerBusy"),
            _ => env.notice("pickerFailed"),
        }
        self.preparing = false;
        self.finish_job(env, job);
    }
}
