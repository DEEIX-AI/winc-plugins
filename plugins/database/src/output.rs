//! The page of a query result in the pane beside an open database.

use crate::link::{BUTTON, Link, Shown, Size, alarm, beside, fitted, lock, muted, row, space};
use serde_json::{Value, json};
use std::collections::hash_map::RandomState;
use std::fs::{DirBuilder, File};
use std::hash::{BuildHasher, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use winc_plugin::{Host, has};

/// The page of a query result.
pub const RESULT: &str = "result";

/// The private directory holding this process's result marker files, both as created and
/// canonicalized so comparisons stay valid across symlinked temp folders and Windows `\\?\` paths.
#[derive(Clone)]
struct MarkerDir {
    raw: PathBuf,
    real: PathBuf,
}

static DIR: Mutex<Option<MarkerDir>> = Mutex::new(None);

/// The start of the names of the files of this process.
fn prefix() -> String {
    format!("winc-database-{}-", std::process::id())
}

fn nonce() -> u64 {
    RandomState::new().build_hasher().finish()
}

/// Creates a private directory for this process under the system temporary directory.
fn create_dir() -> std::io::Result<MarkerDir> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    for _ in 0..32 {
        let raw = base.join(format!("winc-database-{pid}-{:016x}", nonce()));
        match builder.create(&raw) {
            Ok(()) => {
                let real = raw.canonicalize().unwrap_or_else(|_| raw.clone());
                return Ok(MarkerDir { raw, real });
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        ErrorKind::AlreadyExists,
        "could not create private directory",
    ))
}

/// Returns this process's private marker directory, creating it on first use.
fn dir() -> std::io::Result<MarkerDir> {
    let mut guard = lock(&DIR);
    if let Some(path) = guard.as_ref() {
        return Ok(path.clone());
    }
    let created = create_dir()?;
    *guard = Some(created.clone());
    Ok(created)
}

/// The file that stands for the result page of tab `tab`. Winc opens a further tab of a plugin
/// only for a file.
fn marker_in(dir: &Path, tab: u64) -> PathBuf {
    dir.join(format!("{}{tab}.winc-result", prefix()))
}

/// The tab whose result page the file at `path` stands for, if this process made it.
pub fn source(path: &Value) -> Option<u64> {
    let dir = lock(&DIR).clone()?;
    let path = Path::new(path.as_str()?);
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let parent = path.parent()?;
    let same_dir = parent == dir.raw.as_path()
        || parent == dir.real.as_path()
        || parent
            .canonicalize()
            .is_ok_and(|real_parent| real_parent == dir.real);
    if !same_dir {
        return None;
    }
    if path.extension()?.to_str()? != "winc-result" {
        return None;
    }
    let name = path.file_stem()?.to_str()?;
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
        let path = match dir().and_then(|dir| {
            let path = marker_in(&dir.raw, self.tab);
            match File::create_new(&path) {
                Ok(_) => Ok(path),
                Err(e)
                    if e.kind() == ErrorKind::AlreadyExists
                        && path.symlink_metadata().is_ok_and(|m| m.is_file()) =>
                {
                    Ok(path)
                }
                Err(e) => Err(e),
            }
        }) {
            Ok(path) => path,
            Err(e) => {
                self.arranging.store(false, Ordering::Relaxed);
                let reason = e.to_string();
                let text = (self.host.messages()).format("result.failed", &[("reason", &reason)]);
                return alarm(&self.host, &text);
            }
        };
        let path = path.to_string_lossy().into_owned();
        if has(
            &self.host.init().capabilities()["fields"]["winc/openFile"],
            "beside",
        ) {
            let params = json!({"path":path,"beside":true});
            self.host.notify("winc/openFile", params);
            return self.leave_result();
        }
        self.command("nextPane", move |link, split| {
            let params = json!({"path":path});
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
        if let Some(dir) = lock(&DIR).as_ref() {
            let _ = std::fs::remove_file(marker_in(&dir.raw, self.tab));
        }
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
        let divider = if shown.running {
            json!({"type":"progress","value":null})
        } else {
            json!({"type":"separator"})
        };
        let note = if shown.running { "" } else { &shown.note };
        let footer = crate::link::column(
            8,
            json!([{"type":"separator"}, row(0, json!([beside(note), space(1, BUTTON)]))]),
        );
        let nodes = json!([
            divider,
            {"type":"box","id":"result","grow":true,"children":fitted(&shown.result, &shown.result_size)},
            footer,
        ]);
        send(&self.host, tab, "winc/setTitle", json!({"title":title}));
        let params = json!({"width":"wide","nodes":nodes});
        send(&self.host, tab, "winc/render", params);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_rejects_files_outside_private_dir() {
        let private = dir().unwrap();
        let valid_raw = marker_in(&private.raw, 7);
        assert_eq!(source(&json!(valid_raw.to_str().unwrap())), Some(7));
        let valid_real = marker_in(&private.real, 7);
        assert_eq!(source(&json!(valid_real.to_str().unwrap())), Some(7));

        let shared_tmp = std::env::temp_dir().join(format!("{}7.winc-result", prefix()));
        assert_eq!(source(&json!(shared_tmp.to_str().unwrap())), None);

        let nested = private
            .raw
            .join("sub")
            .join(format!("{}7.winc-result", prefix()));
        assert_eq!(source(&json!(nested.to_str().unwrap())), None);

        let traversal = private
            .raw
            .join("..")
            .join(format!("{}7.winc-result", prefix()));
        assert_eq!(source(&json!(traversal.to_str().unwrap())), None);

        let wrong_ext = private.raw.join(format!("{}7.txt", prefix()));
        assert_eq!(source(&json!(wrong_ext.to_str().unwrap())), None);

        *lock(&DIR) = None;
        let _ = std::fs::remove_dir(&private.raw);
    }
}
