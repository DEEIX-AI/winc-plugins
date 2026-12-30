//! Review of editor writes and file changes reported by ACP tools.

use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use winc_plugin::Cancel;

use crate::acp::Content;
use crate::actions::name_of;
use crate::chats;
use crate::diffstat::line_stats;
use crate::page;
use crate::remote;
use crate::state::{Confirm, Ctx, Dirty, Item, State, Workspace, workspace_path};
use crate::text::*;
use crate::winc::{self, Failure};

// Serialise clicks so a slow comparison cannot replace a later restore.
static REVIEW: Mutex<()> = Mutex::new(());

/// The most bytes of the texts kept from before the edits of the agent.
const MAX_KEPT: usize = 32 << 20;
/// A local file changed this recently may already hold the edit of the tool call that names it.
const RECENT: Duration = Duration::from_secs(2);

/// What was at a path before the agent edited it.
#[derive(Clone, Debug, PartialEq)]
pub enum Before {
    Absent,
    Text(Arc<str>),
    /// A file whose text is not known.
    Unknown,
}

impl Before {
    fn bytes(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            _ => 0,
        }
    }
}

/// The most files whose lines are counted at once.
const MAX_COUNTED: usize = 50;

/// An edit that an agent reported for a file. A text can be the whole file or only the part
/// that changed. `old` is `None` when the edit created the file.
#[derive(Clone)]
struct Edit {
    old: Option<Arc<str>>,
    new: Arc<str>,
    /// Whether the texts are surely the whole file, as those of a write of the plugin are.
    whole: bool,
    at: Instant,
}

#[derive(Clone)]
struct Report {
    /// What was there before the first edit, `None` when it was not looked at in time.
    before: Option<Before>,
    /// The old text of the first edit.
    original: Option<Arc<str>>,
    /// The new text of the latest edit.
    last: Arc<str>,
    /// The reported edits in the order they were made.
    edits: Vec<Edit>,
}

/// `text` with the only occurrence of `from` replaced by `to`.
fn replace_once(text: &str, from: &str, to: &str) -> Option<String> {
    let at = text.find(from)?;
    let step = text[at..].chars().next().map_or(1, char::len_utf8);
    if text
        .get(at + step..)
        .is_some_and(|rest| rest.contains(from))
    {
        return None;
    }
    Some(format!("{}{to}{}", &text[..at], &text[at + from.len()..]))
}

/// `text` with the line ends of `like`.
fn with_line_ends(text: &str, like: &str) -> String {
    if like.contains("\r\n") {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text.to_owned()
    }
}

/// Whether an edit with this old text can stand for the whole file.
fn writes_all(old: Option<&str>) -> bool {
    old.is_none_or(str::is_empty)
}

impl Report {
    /// The text that the edits make of the text from before them, with the line ends of `like`.
    /// `None` when that text is not known or an edit does not fit.
    fn replay(&self, like: &str) -> Option<String> {
        let mut text = match self.before.as_ref()? {
            Before::Absent => String::new(),
            Before::Text(text) => text.to_string(),
            Before::Unknown => return None,
        };
        for edit in &self.edits {
            let new = with_line_ends(&edit.new, like);
            text = match edit.old.as_deref() {
                Some(old) if !old.is_empty() => {
                    replace_once(&text, &with_line_ends(old, like), &new)?
                }
                _ => new,
            };
        }
        Some(text)
    }

    /// The text from before the edits, given the text after them. The outer `None` means that it
    /// cannot be told, the inner `None` that the file did not exist.
    ///
    /// The kept text is the answer when the edits lead from it to the present text. Otherwise the
    /// edits are undone in the present text, which keeps edits of the user in other places.
    fn undo(&self, current: &str) -> Option<Option<String>> {
        let kept = match &self.before {
            Some(Before::Text(text)) => Some(text.to_string()),
            _ => None,
        };
        // An empty text holds nothing to undo the edits in, and nothing that could be lost.
        if self.replay(current).as_deref() == Some(current)
            || (current.is_empty() && kept.is_some())
        {
            return Some(kept);
        }
        let absent = self.before == Some(Before::Absent);
        let mut text = Some(current.to_owned());
        for edit in self.edits.iter().rev() {
            let now = text?;
            let new = with_line_ends(&edit.new, current);
            text = match &edit.old {
                Some(old) => Some(replace_once(&now, &new, &with_line_ends(old, current))?),
                None if now == new && absent => None,
                None => return None,
            };
        }
        // An empty old text can mean an insertion or a file whose text was not reported.
        let unclear = self.edits.iter().any(|e| e.old.as_deref() == Some(""));
        (!unclear || (kept.is_some() && text == kept)).then_some(text)
    }

    /// The lines added and removed by all edits together. An edit without an old text is
    /// compared with the kept text.
    fn counts(&self) -> (usize, usize) {
        if let Some(Before::Text(kept)) = &self.before
            && self.edits.iter().any(|e| writes_all(e.old.as_deref()))
            && let Some(now) = self.replay(kept)
        {
            return line_stats(kept, &now);
        }
        self.edits.iter().fold((0, 0), |(added, removed), edit| {
            let (more, less) = line_stats(edit.old.as_deref().unwrap_or_default(), &edit.new);
            (added + more, removed + less)
        })
    }

    /// Adds the edits of another chat in the order they were made.
    fn merge(&mut self, other: Self) {
        if other.edits[0].at < self.edits[0].at {
            self.before = other.before;
            self.original = other.original;
        }
        self.edits.extend(other.edits);
        self.edits.sort_by_key(|edit| edit.at);
        self.last = Arc::clone(&self.edits[self.edits.len() - 1].new);
    }

    /// The old and the new texts of the edits, each joined by line breaks.
    fn reported(&self) -> (String, String) {
        let olds: Vec<&str> = self.edits.iter().filter_map(|e| e.old.as_deref()).collect();
        let news: Vec<&str> = self.edits.iter().map(|e| &*e.new).collect();
        (olds.join("\n"), news.join("\n"))
    }

    /// Whether the latest edit already contains `old` to `new`, as when an agent writes a file
    /// through the editor and also reports the same edit on its tool call.
    fn covers(&self, old: Option<&str>, new: &str) -> bool {
        let Some(last) = self.edits.last() else {
            return false;
        };
        match (&last.old, old) {
            (Some(before), Some(old)) if last.whole && !old.is_empty() => {
                before.contains(old) && last.new.contains(new)
            }
            _ if last.whole => *last.new == *new,
            (None, None) => *last.new == *new,
            (Some(before), Some(old)) => {
                replace_once(&last.new, new, old).is_some_and(|text| text == **before)
            }
            _ => false,
        }
    }
}

#[derive(Clone)]
pub struct Change {
    pub id: u64,
    path: String,
    pub shown: String,
    // Winc owns the baseline when a write is also reported on a tool call.
    winc_created: Option<bool>,
    /// The lines added and removed since the baseline of Winc, as last read.
    winc_counts: Option<(usize, usize)>,
    report: Option<Report>,
}

impl Change {
    /// The lines added and removed in the file, when known.
    pub fn counts(&self) -> Option<(usize, usize)> {
        match (&self.report, self.winc_created) {
            (Some(report), None) => Some(report.counts()),
            _ => self.winc_counts,
        }
    }

    pub fn created(&self) -> bool {
        self.winc_created.unwrap_or_else(|| {
            self.report.as_ref().is_some_and(|r| match r.before {
                Some(Before::Absent) => writes_all(r.original.as_deref()),
                Some(_) => false,
                None => r.original.is_none(),
            })
        })
    }
}

impl State {
    fn change_for(&mut self, path: &str) -> &mut Change {
        if let Some(at) = self
            .changes
            .iter()
            .position(|c| Path::new(&c.path) == Path::new(path))
        {
            return &mut self.changes[at];
        }
        self.next_id += 1;
        let shown = self
            .workspace
            .as_ref()
            .and_then(|root| Path::new(path).strip_prefix(&root.path).ok())
            .and_then(Path::to_str)
            .unwrap_or(path);
        self.changes.push(Change {
            id: self.next_id,
            path: path.to_owned(),
            shown: shown.to_owned(),
            winc_created: None,
            winc_counts: None,
            report: None,
        });
        self.changes.last_mut().unwrap()
    }

    /// The path under which the changes of the file at `path` are listed. `new` tells that the
    /// agent reported no old text.
    pub fn tracked(&self, path: &str, new: bool) -> Option<String> {
        let workspace = self.workspace.as_ref()?;
        let local = workspace.host.is_none();
        if local && new && Path::new(path).is_symlink() {
            return None;
        }
        let file = workspace.resolve(path)?;
        let folder =
            Path::new(&file) == Path::new(&workspace.path) || (local && Path::new(&file).is_dir());
        (!folder).then_some(file)
    }

    /// Adds an edit that the agent reported for a file. Its texts may be only the changed part.
    /// `before` is what was at the path right before the edit, when known. `whole` tells that the
    /// texts are the whole file.
    fn record_diff(
        &mut self,
        path: &str,
        (old, new): (Option<&str>, &str),
        before: Option<Before>,
        whole: bool,
    ) -> bool {
        let Some(file) = self.tracked(path, old.is_none()) else {
            return false;
        };
        let change = self.change_for(&file);
        let edit = Edit {
            old: old.map(Arc::from),
            new: new.into(),
            whole,
            at: Instant::now(),
        };
        match &mut change.report {
            Some(report) if report.covers(old, new) => {}
            Some(report) => {
                let now = match &before {
                    Some(Before::Text(text)) => Some(&**text),
                    Some(Before::Absent) => Some(""),
                    _ => None,
                };
                // Somebody else changed the file between the edits, so they do not lead from the
                // kept text to this one. Edits that were announced together have the same text
                // from before them.
                let strayed = report.before.is_some()
                    && before != report.before
                    && now.is_some_and(|now| report.replay(now).as_deref() != Some(now));
                // A write of the whole file hides whether somebody else changed it before.
                let unseen = matches!(report.before, Some(Before::Text(_)))
                    && now.is_none()
                    && writes_all(old);
                if strayed || unseen {
                    report.before = Some(Before::Unknown);
                }
                report.last = Arc::clone(&edit.new);
                report.edits.push(edit);
            }
            None => {
                change.report = Some(Report {
                    before,
                    original: edit.old.clone(),
                    last: Arc::clone(&edit.new),
                    edits: vec![edit],
                });
            }
        }
        true
    }

    /// Adds an edit from the finished tool call `at`. Its first edit of a file takes the kept text.
    pub fn record_tool_diff(
        &mut self,
        at: usize,
        path: &str,
        old: Option<&str>,
        new: &str,
    ) -> bool {
        let remote = self.workspace.as_ref().is_some_and(|w| w.host.is_some());
        let file = self.tracked(path, old.is_none());
        let mut before = file
            .as_ref()
            .and_then(|file| self.tools[at].before.remove(file))
            .flatten();
        // The text was read while the agent wrote the file when it is the new text, or on a host
        // the start of it.
        if let Some(Before::Text(text)) = &before
            && writes_all(old)
        {
            let (text, new) = (text.replace("\r\n", "\n"), new.replace("\r\n", "\n"));
            if text == new || (remote && new.starts_with(&text)) {
                before = Some(Before::Unknown);
            }
        }
        if !remote && old.is_none() && before.is_none() && file.is_some_and(|file| existed(&file)) {
            before = Some(Before::Unknown);
        }
        self.record_diff(path, (old, new), before, false)
    }

    /// The files that the tool call `at` is about to edit and that were not looked at for it. A
    /// finished call drops its kept texts.
    pub fn files_to_keep(&mut self, at: usize) -> Vec<String> {
        match self.tools[at].status.as_str() {
            "pending" | "in_progress" if !self.replaying => {}
            "completed" | "failed" => {
                self.tools[at].before.clear();
                return Vec::new();
            }
            _ => return Vec::new(),
        }
        let tool = &self.tools[at];
        tool.content
            .iter()
            .filter_map(|content| match content {
                Content::Diff { path, old, .. } => self.tracked(path, old.is_none()),
                _ => None,
            })
            .filter(|file| !tool.before.contains_key(file))
            .collect()
    }

    /// The files that the tool call `id` is about to edit, whose kept texts are dropped.
    pub fn files_to_keep_again(&mut self, id: &str) -> Vec<String> {
        let Some(at) = self.tools.iter().position(|tool| tool.id == id) else {
            return Vec::new();
        };
        self.tools[at].before.clear();
        self.files_to_keep(at)
    }

    /// The bytes of all kept texts.
    fn kept_bytes(&self) -> usize {
        let tools = self.tools.iter().flat_map(|tool| tool.before.values());
        let reports = self.changes.iter().filter_map(|c| c.report.as_ref());
        tools
            .chain(reports.map(|report| &report.before))
            .flatten()
            .map(Before::bytes)
            .sum()
    }

    fn set_changes(&mut self, list: Vec<winc::Change>) {
        for change in &mut self.changes {
            change.winc_created = None;
        }
        for change in list {
            if self.workspace.as_ref().is_some_and(|root| {
                root.host.is_none() && Path::new(&change.path).starts_with(&root.path)
            }) {
                self.change_for(&change.path).winc_created = Some(change.created);
            }
        }
        self.changes
            .retain(|c| c.winc_created.is_some() || c.report.is_some());
    }

    fn adopt_changes(&mut self, changes: Vec<Change>) {
        for mut change in changes {
            let Some(report) = change.report.take() else {
                continue;
            };
            if let Some(known) = self
                .changes
                .iter_mut()
                .find(|c| Path::new(&c.path) == Path::new(&change.path))
            {
                if let Some(own) = &mut known.report {
                    own.merge(report);
                } else {
                    known.report = Some(report);
                }
            } else {
                self.next_id += 1;
                change.id = self.next_id;
                change.report = Some(report);
                self.changes.push(change);
            }
        }
    }
}

/// The paths of the changes that the chats list, and whether an agent created the file.
pub fn listed(ctx: &Ctx) -> BTreeMap<String, bool> {
    let mut list = BTreeMap::new();
    for chat in chats::all(ctx) {
        let state = chat.lock();
        list.extend((state.changes.iter()).map(|change| (change.path.clone(), change.created())));
    }
    list
}

/// Takes over the reported changes of a chat that was closed. In a file that this chat lists
/// itself the edits join its own.
pub fn adopt(ctx: &Ctx, changes: Vec<Change>) {
    ctx.lock().adopt_changes(changes);
    page::touch(ctx, &[Dirty::Review]);
    refresh(ctx);
}

/// Whether nothing exists at `path`. It is `false` when that cannot be told.
fn missing(place: &Workspace, path: &str) -> bool {
    match &place.host {
        Some(host) => remote::absent(host, path),
        None => fs::symlink_metadata(path).is_err_and(|e| e.kind() == ErrorKind::NotFound),
    }
}

/// Whether the local file at `path` was there well before its last change. It is `false` when
/// that cannot be told.
fn existed(path: &str) -> bool {
    let times = |meta: fs::Metadata| Some((meta.created().ok()?, meta.modified().ok()?));
    fs::metadata(path)
        .ok()
        .and_then(times)
        .and_then(|(created, modified)| modified.duration_since(created).ok())
        .is_some_and(|age| age > RECENT)
}

/// What is on the disk at `path` now. A text of more than `room` bytes is not kept. `None` when
/// a local file is so new that the agent may already have created it.
pub fn look(ctx: &Ctx, place: &Workspace, path: &str, room: usize) -> Option<Before> {
    let text = if place.host.is_some() {
        winc::read_file(&ctx.host, &Cancel::default(), place, (path, false))
            .ok()
            .flatten()
    } else {
        let meta = fs::metadata(path).ok();
        let changed = meta.as_ref().and_then(|meta| meta.modified().ok());
        // The agent may already have edited a file that changed this recently.
        if changed.is_some_and(|at| at.elapsed().map_or(true, |age| age < RECENT)) {
            return existed(path).then_some(Before::Unknown);
        }
        meta.filter(|meta| meta.len() <= room as u64)
            .and_then(|_| fs::read_to_string(path).ok())
    };
    Some(match text {
        Some(text) if text.len() <= room => Before::Text(text.into()),
        None if missing(place, path) => Before::Absent,
        _ => Before::Unknown,
    })
}

/// Keeps the texts of `files` for the tool call `id` that is about to edit them.
pub fn keep_texts(ctx: &Ctx, id: &str, files: Vec<String>) {
    for file in files {
        let room = MAX_KEPT.saturating_sub(ctx.lock().kept_bytes());
        let before = look(ctx, &workspace(ctx), &file, room);
        if let Some(tool) = ctx.lock().tools.iter_mut().find(|tool| tool.id == id)
            && matches!(tool.status.as_str(), "pending" | "in_progress")
        {
            tool.before.insert(file, before);
        }
    }
}

/// Records a write to a file on an SSH host with what was there before. Winc lists the changes
/// of local files only, so the plugin keeps the whole texts of the writes as edits.
pub fn record_remote_write(ctx: &Ctx, path: &str, before: Before, content: &str) {
    let old = match &before {
        Before::Absent => None,
        Before::Text(text) => Some(Arc::clone(text)),
        Before::Unknown => return,
    };
    if ctx
        .lock()
        .record_diff(path, (old.as_deref(), content), Some(before), true)
    {
        page::touch(ctx, &[Dirty::Review]);
    }
}

/// Restores a deleted local file after verifying that `path` lies inside `root`, lies outside
/// `.git`, and has no symlink components along its ancestors or target.
fn restore_local(root: &str, path: &str, content: &str) -> std::io::Result<()> {
    let denied = |reason: &str| std::io::Error::new(ErrorKind::PermissionDenied, reason);
    let file = Path::new(path);
    if !file.is_absolute() || file.components().any(|part| part == Component::ParentDir) {
        return Err(denied("path is outside the workspace folder"));
    }
    let real_root = fs::canonicalize(root)?;
    let relative = file
        .strip_prefix(root)
        .or_else(|_| file.strip_prefix(&real_root))
        .map_err(|_| denied("path is outside the workspace folder"))?;
    let mut walked = real_root.clone();
    for component in relative.components() {
        match component {
            Component::Normal(part) => {
                if part.eq_ignore_ascii_case(".git") {
                    return Err(denied("refusing to write inside .git"));
                }
                walked.push(part);
                match fs::symlink_metadata(&walked) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        return Err(denied("refusing to write through a symlink"));
                    }
                    Ok(_) => {}
                    Err(err) if err.kind() == ErrorKind::NotFound => {}
                    Err(err) => return Err(err),
                }
            }
            Component::CurDir => {}
            _ => return Err(denied("invalid path component")),
        }
    }
    let parent = file
        .parent()
        .ok_or_else(|| denied("path has no parent folder"))?;
    let name = file
        .file_name()
        .ok_or_else(|| denied("path has no file name"))?;
    if name.eq_ignore_ascii_case(".git") {
        return Err(denied("refusing to write inside .git"));
    }
    let real_parent = fs::canonicalize(parent)?;
    let rel_parent = real_parent
        .strip_prefix(&real_root)
        .map_err(|_| denied("path is outside the workspace folder"))?;
    if rel_parent
        .components()
        .any(|part| part.as_os_str().eq_ignore_ascii_case(".git"))
    {
        return Err(denied("refusing to write inside .git"));
    }
    let target = real_parent.join(name);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(denied("target path already exists"));
    }
    let mut handle = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)?;
    handle.write_all(content.as_bytes())
}

/// Accepts the text of a file that somebody else changed after the last write of the plugin, so
/// that Winc allows the next write. Nothing happens while the file has unsaved text.
pub fn accept_outside_edit(ctx: &Ctx, place: &Workspace, path: &str) -> bool {
    let cancel = Cancel::default();
    let read = |unsaved| {
        winc::read_file(&ctx.host, &cancel, place, (path, unsaved))
            .ok()
            .flatten()
    };
    let Ok(old) = winc::baseline(&ctx.host, &cancel, place, path) else {
        return false;
    };
    let saved = read(false);
    if read(true) != saved {
        return false;
    }
    // A deleted file goes back to the disk first, so that Winc keeps its text again.
    if saved.is_none()
        && (place.host.is_some()
            || !missing(place, path)
            || old.is_some_and(|old| restore_local(&place.path, path, &old).is_err()))
    {
        return false;
    }
    let dropped = winc::keep_changes(&ctx.host, &cancel, Some(&[path.to_owned()])).is_ok();
    if dropped {
        ctx.chats().dropped(path);
    }
    dropped
}

/// Reads the list of changes again and updates the open comparison tabs.
pub fn refresh(ctx: &Ctx) {
    reload(ctx);
    let _guard = REVIEW.lock().unwrap_or_else(PoisonError::into_inner);
    let open: Vec<_> = {
        let state = ctx.lock();
        let shown = |c: &&Change| state.open_diffs.contains_key(Path::new(&c.path));
        state.changes.iter().filter(shown).cloned().collect()
    };
    for change in open {
        let _ = compare(ctx, &change, true);
    }
}

/// A late reply must not undo a newer refresh or a review decision.
fn reload(ctx: &Ctx) {
    let seq = {
        let mut state = ctx.lock();
        if state
            .workspace
            .as_ref()
            .is_some_and(|root| root.host.is_some())
        {
            return;
        }
        state.review_seq += 1;
        state.review_seq
    };
    let Ok(mut list) = winc::list_changes(&ctx.host, &Cancel::default()) else {
        return;
    };
    let current = |state: &State| state.review_seq == seq;
    let rows = {
        let state = ctx.lock();
        if !current(&state) {
            return;
        }
        // A file is reviewed in the chat that wrote it last. The edits that a chat reports tell
        // its own changes apart when several chats wrote the file.
        let chats = ctx.chats();
        list.retain(|change| {
            let own = state.changes.iter().find(|c| c.path == change.path);
            let reported = own.is_some_and(|c| c.report.is_some());
            !chats.is_of_other(&change.path, state.chat)
                && !(reported && chats.is_shared(&change.path))
        });
        match (state.changes_open, list.len()) {
            (true, _) => MAX_COUNTED,
            (_, 1) => 1,
            _ => 0,
        }
    };
    // The rows show their counts, which Winc does not report. They are read before the rows are
    // listed, so that no row appears without its count.
    let counts: Vec<_> = (list.iter().take(rows))
        .filter_map(|change| Some((change.path.clone(), winc_counts(ctx, &change.path)?)))
        .collect();
    {
        let mut state = ctx.lock();
        if !current(&state) {
            return;
        }
        state.set_changes(list);
        for (path, counts) in counts {
            if let Some(change) = state.changes.iter_mut().find(|c| c.path == path) {
                change.winc_counts = Some(counts);
            }
        }
    }
    page::touch(ctx, &[Dirty::Review]);
}

/// The lines added and removed in a file since the baseline of Winc.
fn winc_counts(ctx: &Ctx, path: &str) -> Option<(usize, usize)> {
    let cancel = Cancel::default();
    let place = workspace(ctx);
    let now = winc::read_file(&ctx.host, &cancel, &place, (path, true)).ok()??;
    let before = winc::baseline(&ctx.host, &cancel, &place, path).ok()?;
    Some(line_stats(&before.unwrap_or_default(), &now))
}

fn report(ctx: &Ctx, error: Failure) {
    ctx.lock().items.push(Item::Notice {
        text: error.message,
        tone: "error",
    });
    page::touch(ctx, &[Dirty::Chat]);
}

fn workspace(ctx: &Ctx) -> Workspace {
    ctx.lock().workspace.clone().unwrap_or(Workspace::local(""))
}

/// The refusal to reject a change.
fn refused(ctx: &Ctx, change: &Change) -> Failure {
    Failure::new(ctx.format(ERROR_FILE_CHANGED, &[("path", &change.shown)]))
}

/// The present text of a changed file, `None` when it is not text. A deleted file has an empty
/// text when the agent reported that nothing is left of it.
fn present(
    ctx: &Ctx,
    place: &Workspace,
    change: &Change,
    unsaved: bool,
) -> Result<Option<String>, Failure> {
    let emptied = change.report.as_ref().is_some_and(|r| r.last.is_empty());
    if emptied && missing(place, &change.path) {
        return Ok(Some(String::new()));
    }
    let file = (change.path.as_str(), unsaved);
    winc::read_file(&ctx.host, &Cancel::default(), place, file)
}

fn current_text(ctx: &Ctx, change: &Change) -> Result<String, Failure> {
    present(ctx, &workspace(ctx), change, true)?
        .ok_or_else(|| Failure::new(ctx.format(ERROR_NOT_TEXT, &[("path", &change.path)])))
}

fn show(
    ctx: &Ctx,
    (key, path): (&Path, &str),
    title: &str,
    (left, right): (&str, &str),
    refresh: bool,
) -> Result<(), Failure> {
    let (id, opening) = {
        let mut state = ctx.lock();
        match state.open_diffs.get(key) {
            Some(id) => (id.clone(), false),
            None if refresh => return Ok(()),
            None => {
                state.next_id += 1;
                let id = format!("agent-review:{}:{}", state.chat, state.next_id);
                state.open_diffs.insert(key.into(), id.clone());
                (id, true)
            }
        }
    };
    let result = winc::show_diff(
        &ctx.host,
        &Cancel::default(),
        (&id, title),
        &name_of(path),
        (left, right),
    );
    if result.is_err() && opening {
        ctx.lock().open_diffs.remove(key);
    }
    result
}

/// The text of a tracked file from before the agent changed it, `None` when the file did not
/// exist, and the text of the file now.
fn reconstruct(
    ctx: &Ctx,
    change: &Change,
    report: &Report,
    place: &Workspace,
) -> Result<(Option<String>, String), Failure> {
    present(ctx, place, change, true)?
        .and_then(|now| Some((report.undo(&now)?, now)))
        .ok_or_else(|| refused(ctx, change))
}

/// Shows the comparison of a changed file. With `refresh` only a tab that is open is updated.
fn compare(ctx: &Ctx, change: &Change, refresh: bool) -> Result<(), Failure> {
    let path = &change.path;
    let now = current_text(ctx, change)?;
    let (left, right) = match (&change.report, change.winc_created) {
        (Some(report), None) => match report.undo(&now) {
            Some(before) => (before.unwrap_or_default(), now),
            None => report.reported(),
        },
        _ => {
            let baseline = winc::baseline(&ctx.host, &Cancel::default(), &workspace(ctx), path)?;
            (baseline.unwrap_or_default(), now)
        }
    };
    show(
        ctx,
        (Path::new(path), path),
        &change.shown,
        (&left, &right),
        refresh,
    )
}

pub fn diff(ctx: &Ctx, id: u64) {
    let _guard = REVIEW.lock().unwrap_or_else(PoisonError::into_inner);
    let change = ctx.lock().changes.iter().find(|c| c.id == id).cloned();
    if let Some(change) = change
        && let Err(error) = compare(ctx, &change, false)
    {
        report(ctx, error);
        reload(ctx);
    }
}

/// Tool previews show the texts supplied by the tool call in a tab of their own, also for a
/// file with a change.
pub fn tool_diff(ctx: &Ctx, path: &str, old: &str, new: &str) {
    let _guard = REVIEW.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(place) = ctx.lock().workspace.clone() else {
        return;
    };
    let file = place
        .host
        .is_none()
        .then(|| workspace_path(&place.path, path))
        .flatten()
        .unwrap_or_else(|| PathBuf::from(path));
    let path = file.to_str().unwrap_or(path);
    let title = file
        .strip_prefix(&place.path)
        .ok()
        .and_then(Path::to_str)
        .unwrap_or(path);
    let key = PathBuf::from(format!("preview:{path}"));
    if let Err(error) = show(ctx, (&key, path), title, (old, new), false) {
        report(ctx, error);
    }
}

/// Check both the open buffer and the disk in case either has been edited independently.
fn unchanged(root: &str, path: &str, buffer: Option<&str>, expected: &str) -> bool {
    let file = Path::new(path);
    buffer == Some(expected)
        && workspace_path(root, path).as_deref() == Some(file)
        && file.strip_prefix(root).is_ok_and(|relative| {
            !relative
                .components()
                .any(|part| part.as_os_str().eq_ignore_ascii_case(".git"))
        })
        && fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file())
        && fs::read(file).is_ok_and(|bytes| bytes == expected.as_bytes())
}

/// Whether the file on an SSH host still holds `expected`, in the open buffer and on the host.
fn remote_unchanged(ctx: &Ctx, place: &Workspace, change: &Change, expected: &str) -> bool {
    let read = |unsaved| present(ctx, place, change, unsaved);
    let in_git = change
        .path
        .split('/')
        .any(|part| part.eq_ignore_ascii_case(".git"));
    !in_git
        && read(true).ok().flatten().as_deref() == Some(expected)
        && read(false).ok().flatten().as_deref() == Some(expected)
}

fn trash(path: &str) -> std::io::Result<()> {
    let mut command = if cfg!(target_os = "macos") {
        let mut trash = Command::new("/usr/bin/trash");
        trash.arg(path);
        trash
    } else if cfg!(target_os = "linux") {
        let mut gio = Command::new("gio");
        gio.args(["trash", path]);
        gio
    } else if cfg!(windows) {
        // Pass the path as data, including any PowerShell metacharacters.
        let mut powershell = Command::new("powershell.exe");
        powershell.env("WINC_TRASH_PATH", path).args([
            "-NoProfile", "-NonInteractive", "-Command",
            "$ErrorActionPreference = 'Stop'; Add-Type -AssemblyName Microsoft.VisualBasic; \
             [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($env:WINC_TRASH_PATH, 'OnlyErrorDialogs', 'SendToRecycleBin')",
        ]);
        powershell
    } else {
        return fs::remove_file(path);
    };
    match command.output() {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(std::io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => fs::remove_file(path),
        Err(error) => Err(error),
    }
}

pub fn keep(ctx: &Ctx, id: Option<u64>) {
    settle(ctx, id, false);
}

pub fn reject(ctx: &Ctx, id: Option<u64>) {
    settle(ctx, id, true);
}

fn can_delete_local(root: &str, path: &str, report: &Report, now: &str) -> bool {
    report.before == Some(Before::Absent) && unchanged(root, path, Some(now), now)
}

fn apply_remote(
    ctx: &Ctx,
    change: &Change,
    place: &Workspace,
    reject: bool,
) -> Result<(), Failure> {
    let path = &change.path;
    let Some(report) = change.report.as_ref().filter(|_| reject) else {
        return Ok(());
    };
    if change.created() && missing(place, path) {
        return Ok(());
    }
    let (before, now) = reconstruct(ctx, change, report, place)?;
    // Files on the host are deleted for good, so the plugin must have seen that there was none.
    let deletable = report.before == Some(Before::Absent);
    if (before.is_none() && !deletable) || !remote_unchanged(ctx, place, change, &now) {
        return Err(refused(ctx, change));
    }
    match before {
        Some(old) => winc::write_file(&ctx.host, &Cancel::default(), place, path, &old),
        None => {
            let host = place.host.clone().unwrap_or_default();
            remote::delete_inside(ctx, &host, &place.path, path).map_err(Failure::new)
        }
    }
}

fn apply(ctx: &Ctx, change: &Change, reject: bool) -> Result<(), Failure> {
    let cancel = Cancel::default();
    let place = workspace(ctx);
    if place.host.is_some() {
        return apply_remote(ctx, change, &place, reject);
    }
    let path = &change.path;
    let paths = Some(std::slice::from_ref(path));
    let gone = change.created() && missing(&place, path);
    if !reject || gone {
        let kept = release(ctx, path, false);
        // Winc has nothing to drop for a file that only the agent reported.
        return if change.winc_created.is_none() {
            Ok(())
        } else {
            kept
        };
    }
    let id = ctx.lock().chat;
    let Some(report) = change
        .report
        .as_ref()
        .filter(|_| change.winc_created.is_none())
    else {
        // The text that Winc kept would undo the changes of other chats as well.
        if ctx.chats().lacks_others(path, id) {
            return Err(refused(ctx, change));
        }
        // Winc restores no deleted file, so its text goes back to the disk first.
        if missing(&place, path)
            && let Some(old) = winc::baseline(&ctx.host, &cancel, &place, path)?
        {
            restore_local(&place.path, path, &old)
                .map_err(|e| Failure::new(format!("{}: {e}", change.shown)))?;
        } else {
            winc::reject_changes(&ctx.host, &cancel, paths)
                .map_err(|error| Failure::new(format!("{}: {}", change.shown, error.message)))?;
        }
        return release(ctx, path, true);
    };
    match reconstruct(ctx, change, report, &place)? {
        (Some(old), _) => {
            let write = || winc::write_file(&ctx.host, &cancel, &place, path, &old);
            write().or_else(|error| {
                // Another chat may have changed the file without Winc.
                let allowed = {
                    let chats = ctx.chats();
                    chats.is_shared(path) && !chats.is_needed(path, id)
                };
                if error.code == winc::CHANGED && allowed && accept_outside_edit(ctx, &place, path)
                {
                    write()
                } else {
                    Err(error)
                }
            })?;
        }
        (None, now) => {
            if !can_delete_local(&place.path, path, report, &now) {
                return Err(refused(ctx, change));
            }
            trash(path).map_err(|e| Failure::new(format!("{}: {e}", change.shown)))?;
        }
    }
    release(ctx, path, true)
}

/// Lets Winc drop the text that it kept of a file, unless another chat still needs it.
fn release(ctx: &Ctx, path: &str, rejected: bool) -> Result<(), Failure> {
    let id = ctx.lock().chat;
    if ctx.chats().settled(path, id, rejected) {
        winc::keep_changes(&ctx.host, &Cancel::default(), Some(&[path.to_owned()]))?;
    }
    Ok(())
}

fn settle(ctx: &Ctx, id: Option<u64>, reject: bool) {
    // Another chat may have written a file since the rows were drawn.
    reload(ctx);
    let _guard = REVIEW.lock().unwrap_or_else(PoisonError::into_inner);
    let changes: Vec<_> = ctx
        .lock()
        .changes
        .iter()
        .filter(|c| id.is_none_or(|id| c.id == id))
        .map(|c| c.id)
        .collect();
    for id in changes {
        let Some(change) = ctx.lock().changes.iter().find(|c| c.id == id).cloned() else {
            continue;
        };
        if let Err(error) = apply(ctx, &change, reject) {
            report(ctx, error);
            continue;
        }
        let open = {
            let mut state = ctx.lock();
            state.review_seq += 1;
            // An agent can report another edit while Winc is handling the request.
            state.changes.retain(|c| {
                c.id != change.id
                    || match (&change.report, &c.report) {
                        (Some(old), Some(new)) => !Arc::ptr_eq(&old.last, &new.last),
                        (None, Some(_)) => true,
                        _ => false,
                    }
            });
            if reject {
                // A running tool call read the text that has just been replaced.
                for tool in &mut state.tools {
                    if let Some(before) = tool.before.get_mut(&change.path) {
                        *before = Some(Before::Unknown);
                    }
                }
            }
            state.open_diffs.contains_key(Path::new(&change.path))
        };
        if open {
            let text = if reject && change.created() {
                Ok(String::new())
            } else {
                current_text(ctx, &change)
            };
            let key = Path::new(&change.path);
            if let Err(error) = text
                .and_then(|now| show(ctx, (key, &change.path), &change.shown, (&now, &now), true))
            {
                report(ctx, error);
            }
        }
    }
    {
        let mut state = ctx.lock();
        if state.confirm == Some(Confirm::RejectAll) {
            state.confirm = None;
        }
    }
    page::touch(ctx, &[Dirty::Review]);
    reload(ctx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_survive_refresh_and_share_one_row_with_editor_writes() {
        let root = env!("CARGO_MANIFEST_DIR");
        let edited = concat!(env!("CARGO_MANIFEST_DIR"), "/src/review.rs");
        let created = concat!(env!("CARGO_MANIFEST_DIR"), "/added.rs");
        let mut state = State::new();
        state.workspace = Some(Workspace::local(root));
        assert!(!state.record_diff("relative.rs", (None, "x"), None, false));
        assert!(!state.record_diff(&format!("{root}-sibling/file.rs"), (None, "x"), None, false));
        state.record_diff(edited, (Some("original"), "first"), None, false);
        state.record_diff(edited, (Some("first"), "second"), None, false);
        state.record_diff(created, (None, "one"), None, false);
        state.record_diff(created, (Some("one"), "two"), None, false);
        state.set_changes(vec![]);
        assert_eq!(state.changes.len(), 2);
        let edit = &state.changes[0];
        assert_eq!(
            edit.report.as_ref().unwrap().original.as_deref(),
            Some("original")
        );
        let id = edit.id;
        state.set_changes(vec![winc::Change {
            path: edited.into(),
            created: false,
        }]);
        assert_eq!(state.changes.len(), 2);
        assert_eq!(state.changes[0].id, id);
        assert!(state.changes[1].created());
        assert_eq!(&*state.changes[1].report.as_ref().unwrap().last, "two");
        state.reset_chat();
        assert_eq!(state.changes.len(), 2);
        assert_eq!(state.changes[0].id, id);
        assert!(state.changes[0].report.is_some());
    }

    #[test]
    fn removal_requires_both_buffer_and_disk_to_match_the_last_report() {
        let root = env!("CARGO_MANIFEST_DIR");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let disk = fs::read_to_string(path).unwrap();
        assert!(unchanged(root, path, Some(&disk), &disk));
        assert!(!unchanged(root, path, Some("unsaved"), &disk));
        assert!(!unchanged(root, path, Some("previous"), "previous"));
        assert!(!unchanged(root, path, None, ""));
        assert!(!unchanged(&format!("{root}/src"), path, Some(&disk), &disk));
    }

    fn report(edits: &[(Option<&str>, &str)]) -> Report {
        let edits: Vec<Edit> = edits
            .iter()
            .map(|(old, new)| Edit {
                old: old.map(Arc::from),
                new: Arc::from(*new),
                whole: false,
                at: Instant::now(),
            })
            .collect();
        Report {
            before: None,
            original: edits[0].old.clone(),
            last: Arc::clone(&edits.last().unwrap().new),
            edits,
        }
    }

    #[test]
    fn undoing_snippet_edits_gives_the_whole_original() {
        let one = report(&[(Some("third line"), "third line\nfourth line")]);
        let now = "line1\nline two\nthird line\nfourth line\n";
        assert_eq!(
            one.undo(now),
            Some(Some("line1\nline two\nthird line\n".to_owned()))
        );
        let mut created = report(&[(None, "a"), (Some("a"), "ab")]);
        created.before = Some(Before::Absent);
        assert_eq!(created.undo("ab"), Some(None));
    }

    #[test]
    fn local_reject_refuses_to_delete_when_before_is_unknown() {
        let root = env!("CARGO_MANIFEST_DIR");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let disk = fs::read_to_string(path).unwrap();

        let unverified = report(&[(None, "a"), (Some("a"), "ab")]);
        assert_eq!(unverified.undo("ab"), None);

        let mut single = report(&[(None, &disk)]);
        assert_eq!(single.undo(&disk), None);
        assert!(!can_delete_local(root, path, &single, &disk));

        single.before = Some(Before::Unknown);
        assert_eq!(single.undo(&disk), None);
        assert!(!can_delete_local(root, path, &single, &disk));

        single.before = Some(Before::Absent);
        assert_eq!(single.undo(&disk), Some(None));
        assert!(can_delete_local(root, path, &single, &disk));
    }

    #[test]
    fn adopt_keeps_reported_edits_when_existing_change_has_no_report() {
        let root = env!("CARGO_MANIFEST_DIR");
        let edited = concat!(env!("CARGO_MANIFEST_DIR"), "/src/review.rs");

        let mut target = State::new();
        target.workspace = Some(Workspace::local(root));
        target.set_changes(vec![winc::Change {
            path: edited.into(),
            created: false,
        }]);
        assert_eq!(target.changes.len(), 1);
        assert!(target.changes[0].report.is_none());

        let mut closed = State::new();
        closed.workspace = Some(Workspace::local(root));
        assert!(closed.record_diff(edited, (Some("old"), "new"), None, false));

        target.adopt_changes(closed.changes);
        assert_eq!(target.changes.len(), 1);
        let adopted = target.changes[0].report.as_ref().expect("adopted report");
        assert_eq!(adopted.original.as_deref(), Some("old"));
        assert_eq!(&*adopted.last, "new");
    }

    #[test]
    fn edits_that_do_not_fit_the_text_leave_the_original_unknown() {
        let one = report(&[(Some("x"), "new")]);
        assert_eq!(one.undo("old text"), None);
        assert_eq!(one.undo("new and new"), None);
        assert_eq!(report(&[(None, "a")]).undo("changed"), None);
    }
}
