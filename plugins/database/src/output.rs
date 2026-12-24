//! The page of a query result in the pane beside an open database.

use crate::link::{BUTTON, Link, Shown, Size, alarm, beside, fitted, lock, muted, row, space};
use serde_json::{Value, json};
use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use winc_plugin::Host;

/// The page of a query result.
pub const RESULT: &str = "result";

/// The start of the names of the files of this process.
fn prefix() -> String {
    format!("winc-database-{}-", std::process::id())
}

/// The file that stands for the result page of tab `tab`. Winc opens a further tab of a plugin
/// only for a file.
fn marker(tab: u64) -> PathBuf {
    std::env::temp_dir().join(format!("{}{tab}.winc-result", prefix()))
}

/// The tab whose result page the file at `path` stands for, if this process made it.
pub fn source(path: &Value) -> Option<u64> {
    let name = Path::new(path.as_str()?).file_stem()?.to_str()?;
    name.strip_prefix(&prefix())?.parse().ok()
}

fn send(host: &Host, tab: u64, method: &str, mut params: Value) {
    params["page"] = RESULT.into();
    params["tab"] = tab.into();
    host.notify(method, params);
}

/// Shows the result page `tab` without a result.
pub fn blank(host: &Host, tab: u64) {
    let nodes = json!([muted(host.tr("result.none"))]);
    send(host, tab, "winc/render", json!({"nodes":nodes}));
}

impl Link {
    /// Runs a command of Winc and passes on whether it was available.
    fn command(self: &Arc<Self>, name: &str, then: impl FnOnce(&Arc<Self>, bool) + Send + 'static) {
        let link = self.clone();
        let params = json!({"command":name});
        self.host
            .request_then("winc/runCommand", params, move |_, reply| {
                then(&link, reply.is_ok_and(|r| r["ran"] == true));
            });
    }

    /// Brings the result page to the front in the next pane, or in a new one on the right, and
    /// returns to this page. With `typing` set, an open result page stays where it is, because the
    /// query field loses the cursor when the pane changes.
    pub fn open_result(self: &Arc<Self>, typing: bool) {
        if typing && lock(&self.output).is_some() {
            return;
        }
        if self.arranging.swap(true, Ordering::Relaxed) {
            return;
        }
        self.typing.store(typing, Ordering::Relaxed);
        let path = marker(self.tab);
        if let Err(e) = File::create_new(&path)
            && e.kind() != ErrorKind::AlreadyExists
        {
            self.arranging.store(false, Ordering::Relaxed);
            let reason = e.to_string();
            let text = (self.host.messages()).format("result.failed", &[("reason", &reason)]);
            return alarm(&self.host, &text);
        }
        self.command("nextPane", move |link, split| {
            let params = json!({"path":path.to_string_lossy()});
            link.host.notify("winc/openFile", params);
            if split {
                link.leave_result();
            } else if lock(&link.output).is_some() {
                link.split_result();
            } else {
                link.single.store(true, Ordering::Relaxed);
                link.arranging.store(false, Ordering::Relaxed);
            }
        });
    }

    /// Moves the result page, which is in front, to a new pane on the right.
    fn split_result(self: &Arc<Self>) {
        self.command("moveToSplitRight", |link, moved| {
            if moved {
                link.leave_result();
            } else {
                link.arranged();
            }
        });
    }

    /// Returns from the pane of the result page.
    fn leave_result(self: &Arc<Self>) {
        self.command("previousPane", |link, _| {
            link.arranged();
            if link.typing.load(Ordering::Relaxed) {
                link.focus();
            }
        });
    }

    fn arranged(&self) {
        self.forget_result();
        self.arranging.store(false, Ordering::Relaxed);
    }

    /// Deletes the file of the result page, so that Winc does not open it in a later session.
    pub fn forget_result(&self) {
        let _ = std::fs::remove_file(marker(self.tab));
    }

    /// Fills the result page that has opened as `tab` with the parameters `p`.
    pub fn result_opened(self: &Arc<Self>, tab: u64, p: &Value) {
        let mut shown = self.shown();
        shown.result_size = Size::opened(p);
        *lock(&self.output) = Some(tab);
        self.show_result(&shown);
        if self.single.swap(false, Ordering::Relaxed) {
            self.arranging.store(true, Ordering::Relaxed);
            self.split_result();
        }
    }

    /// Shows the last result on its page if that is open.
    pub fn show_result(&self, shown: &Shown) {
        let Some(tab) = *lock(&self.output) else {
            return;
        };
        let title = (self.host.messages()).format("result.title", &[("name", &shown.title)]);
        let note = if shown.running {
            self.host.tr("busy")
        } else {
            &shown.note
        };
        let nodes = json!([
            {"type":"box","id":"result","grow":true,"children":fitted(&shown.result, &shown.result_size)},
            row(0, json!([beside(note), space(1, BUTTON)])),
        ]);
        send(&self.host, tab, "winc/setTitle", json!({"title":title}));
        let params = json!({"width":"wide","nodes":nodes});
        send(&self.host, tab, "winc/render", params);
    }
}
