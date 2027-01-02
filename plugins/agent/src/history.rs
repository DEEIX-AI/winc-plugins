//! The past sessions of the current agent in the open folder or in all folders: the ones the agent
//! lists, or else the ones this plugin started, and loading one into the chat.

use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use winc_plugin::Cancel;

use crate::acp::{self, AcpError, ListedSession};
use crate::chats;
use crate::mcp;
use crate::page;
use crate::state::{Ctx, Dirty, HistoryEntry, Item, Phase, State, Workspace};
use crate::store::{Memory, Saved};
use crate::terminals;
use crate::text::*;
use crate::winc;

/// The most characters of a stored title.
const TITLE_CHARS: usize = 80;
/// The most pages of a `session/list` that are read, and the most sessions listed of one folder
/// and of all folders.
const MAX_PAGES: usize = 10;
const MAX_LISTED: usize = 50;
const MAX_LISTED_ALL: usize = 200;

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

/// The seconds that local time is ahead of UTC, read once from the system. UTC is assumed when
/// it cannot be read.
pub fn local_offset() -> i64 {
    static OFFSET: OnceLock<i64> = OnceLock::new();
    *OFFSET.get_or_init(|| {
        let output = if cfg!(windows) {
            Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "[int][TimeZoneInfo]::Local.GetUtcOffset([DateTime]::UtcNow).TotalSeconds",
                ])
                .output()
        } else {
            Command::new("date").arg("+%z").output()
        };
        let text = output
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .unwrap_or_default();
        if cfg!(windows) {
            text.parse().unwrap_or(0)
        } else {
            zone_seconds(&text).unwrap_or(0)
        }
    })
}

/// The seconds of an offset such as `+0530` or `-0800`.
fn zone_seconds(text: &str) -> Option<i64> {
    let sign = match text.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let digits = text
        .get(1..5)
        .filter(|digits| digits.bytes().all(|b| b.is_ascii_digit()))?;
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    Some(sign * (hours * 3600 + minutes * 60))
}

/// The group of the history list a session belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Day {
    Today,
    Yesterday,
    Earlier,
}

/// The calendar day of `time` relative to `now`, both in seconds since the Unix epoch, for a
/// zone that is `offset` seconds ahead of UTC. A session without a time is an earlier one.
pub fn day_of(now: i64, time: Option<i64>, offset: i64) -> Day {
    let Some(time) = time else {
        return Day::Earlier;
    };
    let days = |seconds: i64| (seconds + offset).div_euclid(86_400);
    match days(now) - days(time) {
        ..=0 => Day::Today,
        1 => Day::Yesterday,
        _ => Day::Earlier,
    }
}

/// The title of a session that starts with `text`: its first non-blank line with any appended
/// `<selection>`, `<file>` and `<context>` blocks stripped (even when flattened onto one line).
pub fn title_of(text: &str) -> String {
    let cleaned = strip_context(text);
    let end = [
        "<selection>",
        "<file>\nLocation: ",
        "<file> Location: ",
        "<context>",
    ]
    .iter()
    .filter_map(|start| cleaned.find(start))
    .min()
    .unwrap_or(cleaned.len());
    cleaned[..end]
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
}

/// The text without the blocks that this plugin appends to a message: the added code and the
/// context after it. Text that does not end in such a block is returned as it is.
pub fn strip_context(text: &str) -> &str {
    strip_added(without_context(text))
}

/// The text without the block of context at its end, which is `<context>` with the lines of
/// `session::context_block` and `</context>`.
fn without_context(text: &str) -> &str {
    let trimmed = text.trim_end();
    let Some(body) = trimmed.strip_suffix("\n</context>") else {
        return text;
    };
    let Some(start) = body.rfind("<context>\nWorkspace: ") else {
        return text;
    };
    let mut lines = body[start..].lines().skip(1);
    let ordered = ["Workspace: ", "Active file: ", "Selection: "];
    let mut next = 0;
    for line in lines.by_ref() {
        match ordered[next..]
            .iter()
            .position(|prefix| line.starts_with(prefix))
        {
            Some(at) => next += at + 1,
            None => return text,
        }
    }
    if next < 2 {
        return text;
    }
    text[..start].trim_end()
}

/// The text without the blocks of `context::ContextItem::text_block` at its end.
fn strip_added(mut text: &str) -> &str {
    loop {
        let start = if let Some(body) = text.strip_suffix("\n</selection>") {
            body.rfind("<selection>\nLocation: ")
        } else if let Some(body) = text.strip_suffix("\n</file>") {
            body.rfind("<file>\nLocation: ")
        } else {
            None
        };
        match start {
            Some(start) => text = text[..start].trim_end(),
            None => return text,
        }
    }
}

/// Keeps the open session, with its title so far, among the sessions of this plugin.
fn remember(ctx: &Ctx, with_title: bool) {
    let mut state = ctx.lock();
    let Some(session) = state.session.clone() else {
        return;
    };
    let Some(workspace) = state.workspace.as_ref().map(|workspace| workspace.key()) else {
        return;
    };
    let title = state.session_title.as_deref().unwrap_or_default();
    let title: String = title.chars().take(TITLE_CHARS).collect();
    if with_title && title.is_empty() {
        return;
    }
    let saved = Saved {
        id: session,
        agent: state.provider.clone(),
        workspace,
        title,
        time: now(),
    };
    state.memory.update(|memory| memory.record_session(saved));
}

/// Records a session that has just been opened.
pub fn note_session(ctx: &Ctx, _session: &str) {
    remember(ctx, false);
    crate::chats::save_open_tabs(ctx);
}

/// Records the time and the title of the open session when a turn starts or its title changes.
pub fn note_title(ctx: &Ctx) {
    remember(ctx, true);
    crate::chats::save_open_tabs(ctx);
}

/// The most recent non-empty session recorded for the agent `agent` and the current workspace.
pub fn last_session(state: &State, agent: &str) -> Option<HistoryEntry> {
    let workspace = state.workspace.as_ref()?.key();
    state
        .memory
        .sessions
        .iter()
        .find(|saved| {
            saved.agent == agent && saved.workspace == workspace && !saved.title.is_empty()
        })
        .map(|saved| HistoryEntry {
            id: saved.id.clone(),
            title: saved.title.clone(),
            time: Some(saved.time),
            folder: None,
        })
}

/// The path of the folder of a stored session when it is on the machine of `workspace`.
fn stored_path<'a>(workspace: &Workspace, key: &'a str) -> Option<&'a str> {
    match &workspace.host {
        Some(host) => key.strip_prefix(host.as_str())?.strip_prefix(':'),
        None => Path::new(key).is_absolute().then_some(key),
    }
}

/// `path` when it names another folder than `workspace`.
pub fn other_folder(workspace: &Workspace, path: &str) -> Option<String> {
    let trimmed = |path: &str| path.trim_end_matches('/').to_owned();
    let same = path.is_empty()
        || trimmed(path) == trimmed(&workspace.path)
        || workspace.host.is_none()
            && Path::new(path)
                .canonicalize()
                .is_ok_and(|path| Path::new(&workspace.path).canonicalize().ok() == Some(path));
    (!same).then(|| path.to_owned())
}

/// Shows or hides the history view.
pub fn toggle(ctx: &Ctx) {
    let open = !ctx.lock().history_open;
    list(ctx, open, false);
}

/// Lists the sessions of all folders, or only those of the open one again.
pub fn toggle_all(ctx: &Ctx) {
    let all = !ctx.lock().history_all;
    list(ctx, true, all);
}

/// Shows the history view with the sessions of this folder or of `all` folders, or hides it.
fn list(ctx: &Ctx, open: bool, all: bool) {
    {
        let mut state = ctx.lock();
        state.history_open = open;
        state.history_all = all;
        state.picking = false;
        state.mcp_open = false;
        state.confirm = None;
        state.history_detail = None;
        state.history_loading = state.history_open;
        state.history.clear();
        // The other chats record their sessions too.
        if let Some(stored) = Memory::load() {
            state.memory = stored;
        }
    }
    page::render(ctx);
    if open {
        let ctx = ctx.clone();
        thread::spawn(move || load_list(&ctx));
    } else {
        page::focus_input(ctx);
    }
}

/// Leaves the first message of a session that cannot be resumed and shows the list again.
pub fn back(ctx: &Ctx) {
    ctx.lock().history_detail = None;
    page::render(ctx);
}

/// The sessions that the agent lists of the folder `cwd`, or of all folders, until there are `limit`.
fn listed(conn: &acp::Connection, cwd: Option<&str>, limit: usize) -> Vec<ListedSession> {
    let mut listed = Vec::new();
    let mut params = json!({});
    if let Some(cwd) = cwd {
        params["cwd"] = json!(cwd);
    }
    for _ in 0..MAX_PAGES {
        let Ok(result) = conn.request("session/list", params.clone()) else {
            break;
        };
        let (page, next) = acp::listed_sessions(&result);
        listed.extend(page);
        let Some(next) = next.filter(|_| listed.len() < limit) else {
            break;
        };
        params["cursor"] = json!(next);
    }
    listed
}

/// Reads the list of past sessions and shows it. The sessions of the agent come first when it
/// lists them, otherwise the sessions this plugin started are used.
fn load_list(ctx: &Ctx) {
    let (conn, generation, agent, workspace, caps, all, stored) = {
        let mut state = ctx.lock();
        let Some(workspace) = state.workspace.clone() else {
            state.history_loading = false;
            drop(state);
            page::render(ctx);
            return;
        };
        let stored: Vec<Saved> = state
            .memory
            .sessions
            .iter()
            .filter(|saved| {
                saved.agent == state.provider
                    && (state.history_all || saved.workspace == workspace.key())
                    && !saved.title.is_empty()
            })
            .cloned()
            .collect();
        (
            state.connection.clone(),
            state.generation,
            state.provider.clone(),
            workspace,
            state.caps,
            state.history_all,
            stored,
        )
    };
    let stored = stored.into_iter().filter_map(|saved| {
        Some(HistoryEntry {
            folder: other_folder(&workspace, stored_path(&workspace, &saved.workspace)?),
            id: saved.id,
            title: saved.title,
            time: Some(saved.time),
        })
    });
    let stored: Vec<HistoryEntry> = stored.collect();
    let limit = if all { MAX_LISTED_ALL } else { MAX_LISTED };
    let mut entries = stored.clone();
    if caps.list
        && let Some(conn) = conn
    {
        let listed = listed(&conn, (!all).then_some(&*workspace.path), limit);
        if !listed.is_empty() {
            entries = listed
                .into_iter()
                .map(|item| {
                    let known = stored.iter().find(|entry| entry.id == item.id);
                    HistoryEntry {
                        title: title_of(
                            &item
                                .title
                                .or_else(|| known.map(|entry| entry.title.clone()))
                                .unwrap_or_default(),
                        ),
                        time: item.updated.or_else(|| known.and_then(|entry| entry.time)),
                        folder: all.then(|| other_folder(&workspace, &item.cwd)).flatten(),
                        id: item.id,
                    }
                })
                .collect();
        }
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.time));
    entries.truncate(limit);
    {
        let mut state = ctx.lock();
        if state.generation != generation
            || state.provider != agent
            || !state.history_open
            || state.history_all != all
        {
            return;
        }
        state.history = entries;
        state.history_loading = false;
    }
    page::render(ctx);
}

/// Opens the past session at `index` of the history view. An agent that can neither load nor
/// resume sessions shows the first message of the session instead.
pub fn choose(ctx: &Ctx, index: usize) {
    let entry = {
        let mut state = ctx.lock();
        if !state.caps.load && !state.caps.resume {
            state.history_detail = Some(index);
            None
        } else {
            state.history.get(index).cloned()
        }
    };
    match entry {
        Some(entry) => open(ctx, entry),
        None => page::render(ctx),
    }
}

/// Whether the view offers to delete sessions. Those that the agent lists without being able to
/// delete them stay.
pub fn deletes(state: &State) -> bool {
    state.caps.delete || !state.caps.list
}

/// Deletes the past session `id` in the agent, when it can do that, and in this plugin.
pub fn delete(ctx: &Ctx, id: &str) {
    let (agent, conn) = {
        let state = ctx.lock();
        let conn = state.connection.clone().filter(|_| state.caps.delete);
        (state.provider.clone(), conn)
    };
    if chats::holder(ctx, id).is_none() {
        let done = conn.map_or(Ok(Value::Null), |conn| {
            conn.request("session/delete", json!({"sessionId": id}))
        });
        match done {
            Ok(_) => {
                let mut state = ctx.lock();
                state
                    .memory
                    .update(|memory| memory.remove_session(&agent, id));
                state.history.retain(|entry| entry.id != id);
            }
            Err(error) => winc::notify(&ctx.host, &error.message, true),
        }
    }
    page::render(ctx);
}

/// Asks for a name of the past session at `index` of the history view. The title of the agent
/// comes back when the name is empty. An agent that stores titles gets the new one.
pub fn rename(ctx: &Ctx, index: usize) {
    let (agent, id, title, name, conn) = {
        let state = ctx.lock();
        let Some(entry) = state.history.get(index) else {
            return;
        };
        let title = title_of(&entry.title);
        let name = state.memory.name(&state.provider, &entry.id);
        let name = name.unwrap_or(&title).to_owned();
        let conn = state.connection.clone().filter(|_| state.caps.title);
        (state.provider.clone(), entry.id.clone(), title, name, conn)
    };
    let hint: String = title.chars().take(TITLE_CHARS).collect();
    let texts = (&*ctx.tr(UI_RENAME_CHAT), &*hint);
    let text = match winc::show_input(&ctx.host, &Cancel::default(), texts, &name) {
        Ok(Some(text)) => text,
        Ok(None) => return,
        Err(error) => return winc::notify(&ctx.host, &error.message, true),
    };
    let text: String = text.trim().chars().take(TITLE_CHARS).collect();
    let own = Some(text).filter(|text| !text.is_empty() && *text != title);
    let sent = own.clone().unwrap_or(title);
    set_name(ctx, &agent, &id, own);
    let Some(conn) = conn.filter(|_| !sent.is_empty() && sent != name) else {
        return;
    };
    let ctx = ctx.clone();
    thread::spawn(move || {
        let params = json!({"sessionId": id, "title": sent});
        let Ok(result) = conn.request("session/set_title", params) else {
            return;
        };
        let stored = result["title"].as_str().unwrap_or_default().trim();
        // A later name of the user stays.
        let current = ctx.lock().memory.name(&agent, &id) == Some(&*sent);
        if current && !stored.is_empty() && stored != sent {
            set_name(&ctx, &agent, &id, Some(stored.to_owned()));
        }
    });
}

/// Stores the name of the session `id` for every chat and draws it.
fn set_name(ctx: &Ctx, agent: &str, id: &str, name: Option<String>) {
    let memory = {
        let mut state = ctx.lock();
        (state.memory).update(|memory| memory.set_name(agent, id, name));
        state.memory.clone()
    };
    for chat in chats::all(ctx) {
        chat.lock().memory = memory.clone();
        chats::publish(&chat);
    }
    page::render(ctx);
}

/// Opens a past session in place of the one of this chat.
pub fn open(ctx: &Ctx, entry: HistoryEntry) {
    enum Way {
        Load,
        Resume,
    }
    let (conn, generation, way, old, released, waiting, workspace) = {
        let mut state = ctx.lock();
        let way = match (state.caps.load, state.caps.resume) {
            (true, _) => Way::Load,
            (false, true) => Way::Resume,
            _ => return,
        };
        let (Phase::Ready, false, Some(conn), Some(workspace)) = (
            &state.phase,
            state.prompting,
            state.connection.clone(),
            state.workspace.clone(),
        ) else {
            return;
        };
        let old = state
            .session
            .take()
            .filter(|old| state.caps.close && *old != entry.id);
        let released = state.retire_terminals();
        // A message may have been written while the agent of a new tab started.
        let queue = std::mem::take(&mut state.queue);
        let waiting = state.reset_chat();
        state.queue = queue;
        // After a cancelled start the next one opens the chat again.
        state.resume = Some(entry.clone());
        state.auto_resume = false;
        state.history_open = false;
        state.replaying = matches!(way, Way::Load);
        state.replay_message = None;
        state.session = Some(entry.id.clone());
        state.session_title = Some(title_of(&entry.title)).filter(|title| !title.is_empty());
        state.commands.clear();
        state.phase = Phase::Working(ctx.tr(STEP_SESSION));
        (
            conn,
            state.generation,
            way,
            old,
            released,
            waiting,
            workspace,
        )
    };
    if let Some(old) = old {
        crate::session::close_session(&conn, old);
    }
    crate::state::answer_cancelled(waiting);
    terminals::release_all(ctx, released);
    page::render(ctx);
    page::focus_input(ctx);
    let ctx = ctx.clone();
    thread::spawn(move || {
        let method = match way {
            Way::Load => "session/load",
            Way::Resume => "session/resume",
        };
        let result = mcp::open_session(
            &ctx,
            &conn,
            method,
            json!({"sessionId": entry.id, "cwd": workspace.path}),
        );
        opened(
            &ctx,
            generation,
            &conn,
            &entry,
            matches!(way, Way::Resume),
            result,
        );
    });
}

/// Opens `entry` directly during session startup via `session/load` or `session/resume`,
/// avoiding a throwaway `session/new`. Returns `true` when the session is ready or waiting for
/// authentication, or `false` to fall back to `session/new`.
pub fn open_initial(
    ctx: &Ctx,
    generation: u64,
    conn: &std::sync::Arc<acp::Connection>,
    workspace: &str,
) -> bool {
    let Some((entry, load, auto)) = ({
        let mut state = ctx.lock();
        if state.generation != generation {
            return true;
        }
        let Some(entry) = state.resume.clone() else {
            return false;
        };
        if !state.caps.load && !state.caps.resume {
            state.resume = None;
            state.auto_resume = false;
            return false;
        }
        let load = state.caps.load;
        let auto = state.auto_resume;
        state.replaying = load;
        state.replay_message = None;
        state.session = Some(entry.id.clone());
        state.session_title = Some(title_of(&entry.title)).filter(|title| !title.is_empty());
        Some((entry, load, auto))
    }) else {
        return false;
    };
    crate::session::set_working(ctx, generation, ctx.tr(STEP_SESSION));
    let method = if load {
        "session/load"
    } else {
        "session/resume"
    };
    match mcp::open_session(
        ctx,
        conn,
        method,
        json!({"sessionId": entry.id, "cwd": workspace}),
    ) {
        Ok(reply) => {
            finish_loaded(ctx, generation, conn, &entry, !load, reply);
            true
        }
        Err(error) if error.code == acp::AUTH_REQUIRED && !ctx.lock().auth.is_empty() => {
            let mut state = ctx.lock();
            if state.generation == generation {
                state.replaying = false;
                state.session = None;
                state.phase = Phase::NeedAuth;
                drop(state);
                page::touch(ctx, &Dirty::ALL);
            }
            true
        }
        Err(_) => {
            let mut state = ctx.lock();
            if state.generation != generation {
                return true;
            }
            state.replaying = false;
            state.items.clear();
            state.subagents.clear();
            state.viewing = None;
            state.tools.clear();
            state.session = None;
            state.session_title = None;
            state.resume = None;
            state.auto_resume = false;
            if !auto {
                let text = ctx.tr(NOTICE_REOPEN_FAILED);
                state.items.push(Item::Notice {
                    text,
                    tone: "warning",
                });
                state.paused = state.next_id;
            }
            false
        }
    }
}

/// Applies the reply of a successful `session/load` or `session/resume`.
fn finish_loaded(
    ctx: &Ctx,
    generation: u64,
    conn: &std::sync::Arc<acp::Connection>,
    entry: &HistoryEntry,
    resumed: bool,
    reply: serde_json::Value,
) {
    let (memory, provider, mut choices) = {
        let state = ctx.lock();
        (
            state.memory.clone(),
            state.provider.clone(),
            acp::config_options(&reply["configOptions"]),
        )
    };
    if choices.is_empty()
        && let Some(modes) = acp::session_modes(&reply["modes"])
    {
        choices.push(modes);
    }
    if choices.is_empty() {
        choices.clone_from(&ctx.lock().choices);
    }
    crate::session::apply_memory(conn, &entry.id, &memory, &provider, &mut choices);
    {
        let mut state = ctx.lock();
        if state.generation != generation {
            return;
        }
        state.replaying = false;
        // The agent can end right after its reply.
        if state.connection.is_none() {
            return;
        }
        state.resume = None;
        state.auto_resume = false;
        state.take_waiting(None);
        state.turn_tools = state.tools.len();
        state.choices = choices;
        let title = if entry.title.is_empty() {
            ctx.tr(UI_UNTITLED)
        } else {
            entry.title.clone()
        };
        if resumed {
            let text = ctx.format(NOTICE_RESUMED, &[("title", &title)]);
            state.items.push(Item::Notice { text, tone: "info" });
        }
        state.phase = Phase::Ready;
    }
    remember(ctx, false);
    page::touch(ctx, &Dirty::ALL);
    crate::session::send_next(ctx);
}

/// Handles the reply of `session/load` or `session/resume`. When the agent refuses, a new
/// session is opened.
fn opened(
    ctx: &Ctx,
    generation: u64,
    conn: &std::sync::Arc<acp::Connection>,
    entry: &HistoryEntry,
    resumed: bool,
    result: Result<serde_json::Value, AcpError>,
) {
    match result {
        Ok(reply) => finish_loaded(ctx, generation, conn, entry, resumed, reply),
        Err(_) => {
            {
                let mut state = ctx.lock();
                if state.generation != generation {
                    return;
                }
                state.replaying = false;
                state.items.clear();
                state.subagents.clear();
                state.viewing = None;
                state.tools.clear();
                let text = ctx.tr(NOTICE_REOPEN_FAILED);
                state.items.push(Item::Notice {
                    text,
                    tone: "warning",
                });
                // The messages were written for the chat that did not open.
                state.paused = state.next_id;
                state.resume = None;
                state.auto_resume = false;
                state.session = None;
            }
            if let Err(message) = crate::session::open_session(ctx, generation, conn) {
                crate::session::fail(ctx, generation, message);
            }
        }
    }
}

/// How long ago `time` was, such as `5 min ago`.
pub fn ago(ctx: &Ctx, time: Option<i64>) -> String {
    let Some(time) = time else {
        return String::new();
    };
    let seconds = (now() - time).max(0);
    let (key, count) = match seconds {
        0..60 => return ctx.tr(UI_AGO_NOW),
        60..3600 => (UI_AGO_MINUTES, seconds / 60),
        3600..86_400 => (UI_AGO_HOURS, seconds / 3600),
        _ => (UI_AGO_DAYS, seconds / 86_400),
    };
    ctx.format(key, &[("count", &count.to_string())])
}
