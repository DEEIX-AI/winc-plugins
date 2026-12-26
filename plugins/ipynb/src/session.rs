//! 一个已打开 notebook 的内核、控件和实时输出。
//!
//! 会话把内核的消息交给各单元格的输出收集器和控件管理器，并在执行结束时把输出写入文档。改变显示内容
//! 的方法返回需要重绘的单元格的 `Cell::key`。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use serde_json::Value;

use crate::collector::{CollectorId, Collectors, message_to_output};
use crate::kernel::Kernel;
use crate::model::Notebook;
use crate::msg::Msg;
use crate::widgets::{WIDGET_VIEW_MIME, WidgetManager};

const OUTPUT_TYPES: [&str; 4] = ["stream", "display_data", "execute_result", "error"];

pub struct Session {
    /// notebook 所在的文件夹，内核在其中运行。
    pub path: Option<PathBuf>,
    pub kernel: Option<Kernel>,
    pub widgets: WidgetManager,
    pub collectors: Collectors,
    by_key: HashMap<String, CollectorId>,
    /// 执行尚未结束的单元格。
    pub running: BTreeSet<String>,
    parents: HashMap<String, String>,
    /// 尚未处理完的控件消息和显示该控件的单元格。
    callbacks: HashMap<String, String>,
    /// 视图中的单元格。没有值时表示全部单元格。
    pub visible: Option<HashSet<String>>,
}

impl Session {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            kernel: None,
            widgets: WidgetManager::new(),
            collectors: Collectors::default(),
            by_key: HashMap::new(),
            running: BTreeSet::new(),
            parents: HashMap::new(),
            callbacks: HashMap::new(),
            visible: None,
        }
    }

    /// 单元格最近一次执行的收集器。
    pub fn collector_id(&self, key: &str) -> Option<CollectorId> {
        self.by_key.get(key).copied()
    }

    /// 收集器 `id` 所属的单元格。
    pub fn key_of(&self, id: CollectorId) -> Option<&str> {
        self.by_key
            .iter()
            .find(|(_, c)| **c == id)
            .map(|(k, _)| k.as_str())
    }

    /// 停止内核。单元格失去实时状态。
    pub fn shutdown(&mut self) -> BTreeSet<String> {
        if let Some(mut kernel) = self.kernel.take() {
            kernel.shutdown();
        }
        self.reset_live()
    }

    /// 重启后丢弃控件和实时输出。
    pub fn reset_live(&mut self) -> BTreeSet<String> {
        let mut changed: BTreeSet<String> = self.by_key.keys().cloned().collect();
        changed.extend(self.running.iter().cloned());
        self.widgets.reset();
        self.by_key.clear();
        self.collectors.discard();
        self.running.clear();
        self.parents.clear();
        self.callbacks.clear();
        changed
    }

    /// 清除或删除单元格时，结束单元格与其上次执行的关联。
    pub fn forget(&mut self, key: &str) {
        if let Some(id) = self.by_key.remove(key) {
            self.collectors.reset(id);
            self.collectors.remove(id);
            self.parents.retain(|_, k| k != key);
        }
        self.running.remove(key);
    }

    /// 取下单元格的收集器，之后可以用 [`Session::attach`] 放回。
    pub fn detach(&mut self, key: &str) -> Option<CollectorId> {
        self.by_key.remove(key)
    }

    /// 丢弃取下后不再需要的收集器。
    pub fn release(&mut self, id: Option<CollectorId>) {
        if let Some(id) = id {
            self.collectors.reset(id);
            self.collectors.remove(id);
        }
    }

    /// 放回取下的收集器，并把它的输出写入文档。内核重启后收集器已不存在，此时不改变什么。
    pub fn attach(&mut self, book: &mut Notebook, key: &str, id: CollectorId) {
        if self.collectors.get(id).is_some() {
            self.forget(key);
            self.by_key.insert(key.to_owned(), id);
            self.commit(book, key, id);
        }
    }

    /// 单元格是否有尚未处理完的控件消息。
    pub fn in_callback(&self, key: &str) -> bool {
        self.callbacks.values().any(|k| k == key)
    }

    /// 内核处理完控件消息 `msg_id`。返回显示该控件的单元格。
    pub fn end_callback(&mut self, msg_id: &str) -> Option<String> {
        self.callbacks.remove(msg_id)
    }

    /// 开始为单元格收集请求 `msg_id` 的输出。
    pub fn bind(&mut self, key: &str, msg_id: &str) -> CollectorId {
        self.forget(key);
        let id = self.collectors.create();
        self.collectors.bind(id, msg_id);
        self.by_key.insert(key.to_owned(), id);
        self.parents.insert(msg_id.to_owned(), key.to_owned());
        self.running.insert(key.to_owned());
        id
    }

    /// 结束一次执行。返回单元格是否仍持有该次执行的收集器。
    pub fn finish_run(
        &mut self,
        book: &mut Notebook,
        key: &str,
        collector: CollectorId,
        reply: &Value,
    ) -> bool {
        if self.by_key.get(key) != Some(&collector) {
            return false;
        }
        self.running.remove(key);
        if reply["status"] == "aborted" {
            self.forget(key);
        } else {
            self.collectors
                .set_execution_count(collector, reply["execution_count"].clone());
            self.commit(book, key, collector);
        }
        true
    }

    /// 把收集器的输出写入文档。
    pub fn commit(&mut self, book: &mut Notebook, key: &str, collector: CollectorId) {
        let outputs = self.collectors.outputs(collector).to_vec();
        let count = self
            .collectors
            .get(collector)
            .map_or(Value::Null, |c| c.execution_count.clone());
        if book.set_outputs(key, &outputs, count).is_err() {
            // 执行期间单元格被删除了。
            if self.by_key.get(key) == Some(&collector) {
                self.by_key.remove(key);
                self.collectors.reset(collector);
                self.collectors.remove(collector);
            }
        }
    }

    /// 把控件操作从页面发送到内核。返回需要重绘的单元格。
    pub fn widget_event(
        &mut self,
        book: &Notebook,
        model_id: &str,
        name: &str,
        value: &Value,
    ) -> BTreeSet<String> {
        let messages = self.widgets.event(model_id, name, value);
        let keys = self.cells_showing(book, &BTreeSet::from([model_id.to_owned()]));
        if let Some(kernel) = self.kernel.as_mut() {
            for message in messages {
                let sent = kernel.send_comm_msg(&message.comm_id, &message.data, &message.buffers);
                // 控件回调的输出归显示该控件的单元格。
                if let (Ok(id), Some(key)) = (sent, keys.first())
                    && let Some(collector) = self.by_key.get(key)
                {
                    self.collectors.bind(*collector, &id);
                    self.callbacks.insert(id.clone(), key.clone());
                    self.parents.insert(id, key.clone());
                }
            }
        }
        keys
    }

    /// 处理一条 iopub 消息。返回需要重绘的单元格。
    pub fn iopub(&mut self, book: &mut Notebook, msg: &Msg) -> BTreeSet<String> {
        let kind = msg.msg_type.as_str();
        let mut changed = BTreeSet::new();
        if matches!(kind, "comm_open" | "comm_msg" | "comm_close") {
            let models = self.widgets.handle_message(msg);
            if !models.is_empty() {
                changed.extend(self.cells_showing(book, &models));
            }
        } else if OUTPUT_TYPES.contains(&kind) || kind == "clear_output" {
            let target = msg
                .parent_id
                .as_deref()
                .filter(|p| !p.is_empty())
                .and_then(|p| self.widgets.capture_target(p));
            if let Some(target) = target {
                if kind == "clear_output" {
                    let wait = crate::util::truthy(&msg.content["wait"]);
                    self.widgets.clear_output(&target, wait);
                } else if let Some(output) = message_to_output(msg) {
                    self.widgets.append_output(&target, &output);
                }
                changed.extend(self.cells_showing(book, &BTreeSet::from([target])));
            } else {
                changed.extend(self.collect(book, msg));
            }
        } else if kind == "update_display_data" {
            changed.extend(self.collect(book, msg));
        }
        changed
    }

    fn collect(&mut self, book: &mut Notebook, msg: &Msg) -> BTreeSet<String> {
        let keys: BTreeSet<String> = if msg.msg_type == "update_display_data" {
            let touched = self.collectors.update_display(msg);
            touched
                .into_iter()
                .filter_map(|id| self.key_of(id).map(str::to_owned))
                .collect()
        } else {
            let Some(key) = msg
                .parent_id
                .as_ref()
                .and_then(|p| self.parents.get(p))
                .cloned()
            else {
                return BTreeSet::new();
            };
            let Some(&id) = self.by_key.get(&key) else {
                return BTreeSet::new();
            };
            if self.collectors.handle(id, msg).is_empty() {
                return BTreeSet::new();
            }
            BTreeSet::from([key])
        };
        for key in keys.difference(&self.running.clone()) {
            // 显示更新可能落在已结束的单元格上，所以要写入文档。
            if let Some(&id) = self.by_key.get(key) {
                self.commit(book, key, id);
            }
        }
        keys
    }

    /// 视图中显示某个模型，或显示包含其中某个模型的模型的单元格。
    pub fn cells_showing(
        &mut self,
        book: &Notebook,
        models: &BTreeSet<String>,
    ) -> BTreeSet<String> {
        let mut wanted = models.clone();
        for model in models {
            wanted.extend(self.widgets.dependents(model));
        }
        let mut keys = BTreeSet::new();
        for cell in &book.cells {
            if cell.kind != "code"
                || self
                    .visible
                    .as_ref()
                    .is_some_and(|v| !v.contains(&cell.key))
            {
                continue;
            }
            let outputs = self.outputs(book, &cell.key);
            if view_models(outputs).iter().any(|m| wanted.contains(m)) {
                keys.insert(cell.key.clone());
            }
        }
        keys
    }

    /// 单元格的输出：优先是它执行产生的输出，否则是文档中的输出。
    pub fn outputs<'a>(&'a mut self, book: &'a Notebook, key: &str) -> &'a [Value] {
        match self.by_key.get(key) {
            Some(id) => self.collectors.outputs(*id),
            None => book.cell(key).map_or(&[], |c| c.outputs.as_slice()),
        }
    }
}

fn view_models(outputs: &[Value]) -> Vec<String> {
    outputs
        .iter()
        .filter_map(|o| {
            o["data"][WIDGET_VIEW_MIME]["model_id"]
                .as_str()
                .map(str::to_owned)
        })
        .collect()
}
