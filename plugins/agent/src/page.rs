//! The nodes of the Agent page and the messages that draw and update them.

mod ask;
mod background;
mod chat;
mod composer;
mod context;
mod dock;
mod head;
mod images;
mod servers;
mod subagents;
mod tools;
mod views;

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use winc_plugin::Cancel;

use crate::acp::{AuthKind, Choice, Content, PlanEntry};
use crate::agents::{self, AgentInfo, Readiness, command_line};
use crate::chats;
use crate::icons;
use crate::picker;
use crate::slash;
use crate::state::{Confirm, Ctx, Dirty, Item, Phase, Queued, State, Tool};
use crate::store::Custom;
use crate::text::*;
use crate::winc;

use self::ask::ask_node;
use self::background::message_parts;
pub use self::chat::{animating, tick_node, unused, working_line};
use self::chat::{
    center_shown, chat_compact, chat_empty, chat_id, chat_node, text_node, thinking_node,
};
pub use self::chat::{show_earlier, show_latest, show_question};
pub use self::composer::{BYPASS, bypass_entry, pick_items};
use self::composer::{actions_node, composer_node, input_look, input_node};
pub use self::composer::{can_steer, composer_open, composer_writable, suggestion};
use self::context::context_nodes;
use self::dock::{confirm_overlay, dock_node, question};
pub use self::head::custom_setup_shown;
use self::head::{
    center_node, font_scale, head_node, panel_width, save_node, share, tab_text, text_width,
};
pub use self::images::release as release_images;
use self::images::{attachments_node, message_image, queued_images, tool_images};
use self::servers::{server_nodes, servers_node};
use self::subagents::{subagent_bar, subagent_name, subagent_row};
pub use self::tools::command_of;
use self::tools::{step_node, tool_node};
pub use self::views::picker_parts;
use self::views::{history_nodes, picker_nodes, subagent_nodes};

pub const INPUT: &str = "input";
pub const FILTER: &str = "filter";
pub const CUSTOM_NAME: &str = "customname";
pub const CUSTOM_COMMAND: &str = "customcmd";
pub const CUSTOM_ARGS: &str = "customargs";
pub const CUSTOM_ENV: &str = "customenv";
pub const THINKING: &str = "thinking";
pub const ERROR_DETAILS: &str = "errdetails";
/// The titles of the chats.
pub const TABS: &str = "chats";
const HISTORY: &str = "historylist";
const HEAD: &str = "head";
const CENTER: &str = "center";
pub const CHAT: &str = "chat";
const LIST: &str = "agentlist";
const CUSTOM_ENTRY: &str = "customentry";
const DOCK: &str = "dock";
const PLAN: &str = "plan";
pub const COMPOSER: &str = "composer";
const ACTIONS: &str = "actions";
const ATTACHMENTS: &str = "attachments";
const SERVERS: &str = "servers";
const SAVE: &str = "customsave";
const VIEW: &str = "view";
const CHANGES: &str = "cb";
const SUBAGENT_BAR: &str = "subbar";
const ATTACH_ICON: &str = "icons/attach.svg";
const SPEED_ICONS: [&str; 3] = [
    "icons/speed.svg",
    "icons/speed-on.svg",
    "icons/speed-max.svg",
];
const STEER_ICON: &str = "icons/steer.svg";
const CLOSE_ICON: &str = "icons/close.svg";
const RENAME_ICON: &str = "icons/rename.svg";
const BACK_ICON: &str = "icons/back.svg";
const PREVIOUS_ICON: &str = "icons/previous.svg";
const EXPAND_ICON: &str = "icons/expand.svg";
const SHRINK_ICON: &str = "icons/shrink.svg";
/// The link at the end of an earlier part of the chat.
const LATEST: &str = "latest";
/// The entry in the menu of selected text.
pub const QUOTE: &str = "quote";
/// The gap between the parts of the chat view. The dock and the list of commands bring it
/// themselves, so an empty one takes no room.
pub const VIEW_GAP: u32 = 8;
const DOCK_GAP: u32 = 4;

/// Limits of the rendered conversation, below the limits Winc puts on a page.
const MAX_BYTES: usize = 150_000;
const MAX_LINES: usize = 1500;
const MAX_ITEMS: usize = 120;
/// The most characters of a text node and the most bytes of a Markdown node.
const MAX_TEXT: usize = 100_000;
const MAX_REPLY: usize = 256 * 1024;
/// Winc's strict per-node character limits enforced on `winc/update` (`code`, `button`, `select`,
/// `tabs`, `svg.alt`, and tooltips).
const MAX_NODE_TEXT: usize = 2_000;
const MAX_TOOLTIP: usize = 500;
const MAX_TOOL_TEXT: usize = 360;
/// The lines that an image counts for when the visible part of the chat is chosen.
const IMAGE_LINES: usize = 12;
const MAX_DROPDOWN: usize = 1000;
/// The gap between the dropdowns beside Send.
const SELECT_GAP: u32 = 4;
/// The characters of a connection error reason shown in the chat.
const MAX_REASON: usize = 120;
/// The changed files listed in the review area.
const MAX_CHANGES: usize = 300;
const REVIEW_HEIGHT: u32 = 186;
const PLAN_HEIGHT: u32 = 160;
/// The height of the text and of the input on a permission request. A longer one scrolls.
const REQUEST_HEIGHT: u32 = 240;
/// The lines of terminal output shown on a tool call.
const TAIL_LINES: usize = 8;
/// Display width in text columns of the title of a tool call with its line counts, and of the
/// name of a changed file.
const TOOL_WIDTH: usize = 34;
const FILE_WIDTH: usize = 34;
/// Display width of the longest permission option that fits on a button.
const OPTION_WIDTH: usize = 26;
/// Characters of a command line in the single-line summary row of a tool call.
const COMMAND_WIDTH: usize = 30;
/// Display width of the name of a background task.
const NAME_WIDTH: usize = 48;
/// How long changes are collected before the page is updated.
const FLUSH_DELAY: Duration = Duration::from_millis(50);
/// The longest time between two updates of a reply that is being written.
const MAX_TEXT_DELAY: u64 = 1000;
/// The categories of session options that get a control.
const SHOWN_CATEGORIES: [&str; 5] = [
    "model",
    "context_window",
    "thought_level",
    "mode",
    "sandbox",
];

/// Held while nodes are made and sent, so that none of a chat that is no longer shown follow the
/// page of another.
static DRAWING: Mutex<()> = Mutex::new(());

pub fn drawing() -> MutexGuard<'static, ()> {
    DRAWING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Shows the chats in the editor tab or in the panel. The other page keeps a button that moves
/// them there.
pub fn show_in(ctx: &Ctx, tab: bool) {
    {
        let _drawing = drawing();
        winc::set_in_tab(tab);
        ctx.chats().typing = false;
    }
    if ctx.chats().places[usize::from(!tab)].opened {
        let here = button("here".to_owned(), ctx.tr(UI_HERE), false);
        let center = json!({"type": "box", "grow": true, "align": "center", "children": [here]});
        winc::render_other(&ctx.host, json!([center]));
    }
    render(ctx);
}

/// Moves the chats from the panel to an editor tab or back.
pub fn switch_place(ctx: &Ctx) {
    let tab = !winc::in_tab();
    match winc::show_page(&ctx.host, &Cancel::default(), tab) {
        Ok(()) if ctx.chats().places[usize::from(tab)].opened => {
            show_in(ctx, tab);
            focus_input(ctx);
        }
        Ok(()) => {}
        Err(error) => winc::notify(&ctx.host, &error.message, true),
    }
}

/// Draws the whole page.
pub fn render(ctx: &Ctx) {
    images::upload(ctx);
    let guard = drawing();
    let (nodes, quotes) = {
        let mut state = ctx.lock();
        if !ctx.shows(&state) {
            return;
        }
        let quotes = !covered(&state) && winc::supports(&ctx.host, winc::REV_SELECTION);
        let nodes = if state.picking {
            picker_nodes(ctx, &state)
        } else if state.history_open {
            history_nodes(ctx, &state)
        } else if state.mcp_open {
            server_nodes(ctx, &state)
        } else if let Some(at) = state.viewing {
            subagent_nodes(ctx, &state, at)
        } else {
            state.input_look = input_look(ctx, &state);
            state.shown_commands = slash::shown(&state);
            state.compact_seen = chat_compact(&state);
            state.center_seen = center_shown(&state);
            state.queue_seen = !state.queue.is_empty();
            json!([{
                "type": "box",
                "id": VIEW,
                "grow": true,
                "gap": VIEW_GAP,
                "children": [
                    head_node(ctx, &state),
                    chat_node(ctx, &state),
                    {"type": "box", "gap": 0, "children": [
                        slash::node(ctx, &state),
                        dock_node(ctx, &state),
                        composer_node(ctx, &state),
                    ]},
                ],
            }])
        };
        (nodes, quotes)
    };
    if quotes {
        winc::render_with_menu(&ctx.host, nodes, (QUOTE, &ctx.tr(UI_QUOTE)));
    } else {
        winc::render(&ctx.host, nodes);
    }
    drop(guard);
    images::release(ctx);
    crate::session::resume_ticker(ctx);
}

/// Whether a view replaces the chat and the composer: the picker or the history.
pub fn overlay(state: &State) -> bool {
    state.picking || state.history_open || state.mcp_open
}

/// Whether anything replaces the chat and the composer: a view or a subagent.
pub fn covered(state: &State) -> bool {
    overlay(state) || state.viewing.is_some()
}

/// Marks parts of the page as changed. They are drawn again shortly, together with other
/// changes made in the meantime.
pub fn touch(ctx: &Ctx, parts: &[Dirty]) {
    let start = {
        let mut state = ctx.lock();
        for part in parts {
            if !state.dirty.contains(part) {
                state.dirty.push(*part);
            }
        }
        !std::mem::replace(&mut state.flushing, true)
    };
    if start {
        let ctx = ctx.clone();
        thread::spawn(move || {
            thread::sleep(FLUSH_DELAY);
            flush(&ctx);
        });
    }
}

/// Draws the parts again that depend on the width of the page.
pub fn fit(ctx: &Ctx) {
    touch(ctx, &[Dirty::Actions, Dirty::Status]);
}

/// Gives the input the keyboard focus with the next flush in which it is shown and takes text.
/// Winc refuses the request when the keyboard is outside the panel.
pub fn focus_input(ctx: &Ctx) {
    ctx.lock().refocus = true;
    touch(ctx, &[]);
}

/// Brings the newest part of the chat back when a new request waits for the user.
fn show_waiting(ctx: &Ctx) {
    let mut state = ctx.lock();
    let waiting = state.waiting().is_some();
    let new = !std::mem::replace(&mut state.waiting_shown, waiting) && waiting;
    if new && state.shown_end.take().is_some() {
        state.dirty.push(Dirty::Chat);
    }
}

fn flush(ctx: &Ctx) {
    show_waiting(ctx);
    chats::publish(ctx);
    images::upload(ctx);
    flush_nodes(ctx);
    images::release(ctx);
    let focus = {
        let mut state = ctx.lock();
        ctx.shows(&state)
            && composer_writable(&state)
            && !covered(&state)
            && std::mem::take(&mut state.refocus)
    };
    if focus {
        let _ = winc::focus_input(&ctx.host, &Cancel::default(), INPUT);
    }
}

fn flush_nodes(ctx: &Ctx) {
    let _drawing = drawing();
    let updates = {
        let mut state = ctx.lock();
        state.flushing = false;
        let dirty = std::mem::take(&mut state.dirty);
        if !ctx.shows(&state) {
            return;
        }
        let chat = dirty.contains(&Dirty::Chat);
        let now = Instant::now();
        let mut late = Vec::new();
        let mut out: Vec<(String, Value)> = Vec::new();
        let mut push = |id: String, node: Value| {
            if !out.iter().any(|(known, _)| *known == id) {
                out.push((id, node));
            }
        };
        for part in &dirty {
            match *part {
                Dirty::Status => {
                    push(HEAD.to_owned(), head_node(ctx, &state));
                    if !covered(&state) && !chat && center_shown(&state) {
                        push(CENTER.to_owned(), center_node(ctx, &state));
                    }
                    if !covered(&state) && state.plan_open {
                        push(DOCK.to_owned(), dock_node(ctx, &state));
                    }
                    if state.mcp_open {
                        push(SERVERS.to_owned(), servers_node(ctx, &state));
                    }
                }
                Dirty::Picker if state.picking => {
                    for (id, node) in picker_parts(ctx, &state) {
                        push(id, node);
                    }
                }
                Dirty::Mcp if state.mcp_open => {
                    push(SERVERS.to_owned(), servers_node(ctx, &state));
                }
                _ if overlay(&state) => continue,
                Dirty::Chat => {
                    state.compact_seen = chat_compact(&state);
                    state.center_seen = center_shown(&state);
                    push(chat_id(&state), chat_node(ctx, &state));
                    if let Some(at) = state.viewing {
                        push(SUBAGENT_BAR.to_owned(), subagent_bar(ctx, &state, at));
                    } else if !state.queue.is_empty() || state.queue_seen {
                        state.queue_seen = !state.queue.is_empty();
                        push(DOCK.to_owned(), dock_node(ctx, &state));
                    }
                }
                Dirty::Text(id)
                    if !chat
                        && (state.text_due).is_some_and(|(last, due)| last == id && now < due) =>
                {
                    late.push(*part);
                }
                Dirty::Text(id) => {
                    if let Some(node) = text_node(ctx, &state, id).filter(|_| !chat) {
                        // Every update holds the whole reply, so a longer one follows later.
                        if let Some(source) = node["source"].as_str() {
                            let delay = (source.len() as u64 / 64).min(MAX_TEXT_DELAY);
                            state.text_due = Some((id, now + Duration::from_millis(delay)));
                        }
                        push(node_id(&node), node);
                    }
                }
                Dirty::Tool(_) if !chat && state.concise() => {
                    if working_line(&state) {
                        push(THINKING.to_owned(), thinking_node(ctx, &state));
                    }
                }
                Dirty::Tool(at) if !chat => {
                    if let Some(tool) = state.tools.get(at) {
                        if tool.owner == state.viewing || tool.prompt.is_some() {
                            push(format!("tool{at}"), tool_node(ctx, &state, at, tool));
                        } else if let Some(row) = state.row_of(tool.owner) {
                            push(format!("sub{row}"), subagent_row(ctx, &state, row));
                        }
                    }
                }
                Dirty::Subagent(at) if at < state.subagents.len() => {
                    if state.viewing == Some(at) {
                        push(SUBAGENT_BAR.to_owned(), subagent_bar(ctx, &state, at));
                    } else if let Some(row) = state.row_of(Some(at)).filter(|_| !chat) {
                        push(format!("sub{row}"), subagent_row(ctx, &state, row));
                    }
                }
                _ if covered(&state) => continue,
                Dirty::Actions => push(ACTIONS.to_owned(), actions_node(ctx, &state)),
                Dirty::Attachments => push(ATTACHMENTS.to_owned(), attachments_node(ctx, &state)),
                Dirty::Commands => {
                    state.shown_commands = slash::shown(&state);
                    push(slash::LIST.to_owned(), slash::node(ctx, &state));
                    if state.plan_open || state.changes_open {
                        push(DOCK.to_owned(), dock_node(ctx, &state));
                    }
                    let look = input_look(ctx, &state);
                    if look != state.input_look && !dirty.contains(&Dirty::Status) {
                        push(INPUT.to_owned(), input_node(ctx, &state));
                        state.input_look = look;
                    }
                }
                Dirty::Setup if !chat => push(SAVE.to_owned(), save_node(ctx, &state)),
                Dirty::Plan | Dirty::Review => push(DOCK.to_owned(), dock_node(ctx, &state)),
                _ => {}
            }
        }
        if !covered(&state) && dirty.contains(&Dirty::Status) {
            let look = input_look(ctx, &state);
            if look != state.input_look {
                push(COMPOSER.to_owned(), composer_node(ctx, &state));
                state.input_look = look;
            }
        }
        // The chat gives up its sentence while the dock has content and takes it back when the
        // dock empties, and also refreshes whenever the centre status view appears or disappears.
        // The side that shrinks goes first, so the view never overflows.
        let compact_now = chat_compact(&state);
        let center_now = center_shown(&state);
        if !covered(&state)
            && (compact_now != state.compact_seen || center_now != state.center_seen)
        {
            let shrunk = compact_now && !state.compact_seen;
            state.compact_seen = compact_now;
            state.center_seen = center_now;
            let id = chat_id(&state);
            if !out.iter().any(|(known, _)| *known == id) {
                let node = (id, chat_node(ctx, &state));
                if shrunk {
                    out.insert(0, node);
                } else {
                    out.push(node);
                }
            }
        }
        send_later(ctx, &mut state, late);
        out
    };
    for (id, node) in updates {
        winc::update(&ctx.host, &id, node);
    }
}

/// Touches the texts `late` again once the next update of the reply is due.
fn send_later(ctx: &Ctx, state: &mut State, late: Vec<Dirty>) {
    let Some((_, due)) = state.text_due.filter(|_| !late.is_empty()) else {
        return;
    };
    let waiting = !state.late.is_empty();
    for part in late {
        if !state.late.contains(&part) {
            state.late.push(part);
        }
    }
    if !waiting {
        let ctx = ctx.clone();
        thread::spawn(move || {
            thread::sleep(due.saturating_duration_since(Instant::now()));
            let late = std::mem::take(&mut ctx.lock().late);
            touch(&ctx, &late);
        });
    }
}

fn node_id(node: &Value) -> String {
    node["id"].as_str().unwrap_or_default().to_owned()
}

fn muted(text: impl Into<String>) -> Value {
    json!({"type": "text", "muted": true, "text": text.into()})
}

fn tone(tone: &str, text: impl Into<String>) -> Value {
    json!({"type": "text", "tone": tone, "text": text.into()})
}

fn bold(text: impl Into<String>) -> Value {
    json!({"type": "text", "spans": [{"text": text.into(), "bold": true}]})
}

fn button(id: String, text: String, primary: bool) -> Value {
    json!({"type": "button", "id": id, "text": cut_chars(&text, MAX_NODE_TEXT), "primary": primary})
}

fn subtle_button(id: String, text: String) -> Value {
    json!({"type": "button", "id": id, "text": cut_chars(&text, MAX_NODE_TEXT), "subtle": true})
}

/// An icon button. The text is its tooltip. Non-primary icon buttons use the subtle ghost style.
fn icon_button(id: &str, text: String, icon: &str, primary: bool) -> Value {
    json!({
        "type": "button",
        "id": id,
        "text": cut_chars(&text, MAX_NODE_TEXT),
        "icon": icon,
        "compact": true,
        "primary": primary,
        "subtle": !primary,
        "tooltip": cut_chars(&text, MAX_TOOLTIP),
    })
}

/// The node with a `disabled` flag set.
fn disabled(mut node: Value, off: bool) -> Value {
    if off {
        node["disabled"] = json!(true);
    }
    node
}

fn compact(id: String, label: String, icon: &str, path: &str) -> Value {
    let tooltip = cut_chars(&format!("{label}  {path}"), MAX_TOOLTIP);
    json!({
        "type": "button",
        "id": id,
        "text": cut_chars(&label, MAX_NODE_TEXT),
        "icon": icon,
        "compact": true,
        "subtle": true,
        "tooltip": tooltip,
    })
}

fn file_row(children: Vec<Value>) -> Value {
    json!({"type": "box", "direction": "row", "gap": 4, "children": children})
}

/// A node moved to the right by `width` pixels.
fn inset(width: u32, node: Value) -> Value {
    json!({"type": "box", "direction": "row", "gap": 0, "children": [icons::spacer(width, 1), node]})
}

/// At most `max` bytes of `text`. A text that is cut ends with a mark.
fn cut(text: &str, max: usize) -> String {
    let shown = clip(text, max - '…'.len_utf8());
    if text.len() <= max {
        text.to_owned()
    } else {
        format!("{shown}…")
    }
}

/// At most `max` characters of `text`. A text that is cut ends with an ellipsis.
pub(crate) fn cut_chars(text: &str, max: usize) -> String {
    if text.chars().nth(max).is_none() {
        return text.to_owned();
    }
    let end = text
        .char_indices()
        .nth(max.saturating_sub(1))
        .map_or(text.len(), |(at, _)| at);
    format!("{}…", &text[..end])
}

/// A line or block of monospaced text.
fn mono(text: &str) -> Value {
    json!({"type": "text", "mono": true, "text": cut(text, MAX_TEXT)})
}

fn span(text: impl Into<String>, color: Option<&str>) -> Value {
    match color {
        Some(color) => json!({"text": text.into(), "fg": color}),
        None => json!(text.into()),
    }
}

/// The spans of the counts of added and removed lines behind a name, such as `  +3 -1`. A count
/// of zero is left out.
fn count_spans(added: usize, removed: usize) -> Vec<Value> {
    let mut spans = Vec::new();
    for (count, sign, color) in [(added, '+', "ansi:green"), (removed, '-', "ansi:red")] {
        if count > 0 {
            spans.push(span(if spans.is_empty() { "  " } else { " " }, None));
            spans.push(span(format!("{sign}{count}"), Some(color)));
        }
    }
    spans
}

/// The title of the chat: the one of its session, else the first line of the first message of the
/// user.
pub fn chat_title(state: &State) -> Option<&str> {
    let first = || {
        state.items.iter().find_map(|item| match item {
            Item::User(text) => text.lines().map(str::trim).find(|line| !line.is_empty()),
            _ => None,
        })
    };
    state.session_title.as_deref().or_else(first)
}

/// The name that the user gave the chat, else its title.
pub fn shown_title(state: &State) -> Option<&str> {
    state.name().or_else(|| chat_title(state))
}

/// The text cut to the size of one node.
fn clip(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Shorten paths in display text only. Keep the command and its output intact for ACP.
fn relative(state: &State, text: &str) -> String {
    let Some(root) = state.workspace.as_ref().map(|root| root.path.as_str()) else {
        return text.to_owned();
    };
    let root = root.trim_end_matches(std::path::is_separator);
    if root.is_empty() {
        return text.to_owned();
    }
    let text = strip_cd_prefix(text, root);
    let mut shown = String::new();
    let mut from = 0;
    for (at, _) in text.match_indices(root) {
        if at < from {
            continue;
        }
        let end = at + root.len();
        let boundary = text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || "\'\"([=:".contains(c));
        if boundary
            && end < text.len()
            && let Some(sep) = text[end..]
                .chars()
                .next()
                .filter(|&c| std::path::is_separator(c))
        {
            shown.push_str(&text[from..at]);
            from = end + sep.len_utf8();
        }
    }
    shown.push_str(&text[from..]);
    shown
}

/// Drops a redundant leading `cd <root> && ` from shell command display text.
fn strip_cd_prefix<'a>(text: &'a str, root: &str) -> &'a str {
    let trimmed = text.trim_start();
    let Some(after_cd) = trimmed.strip_prefix("cd ") else {
        return text;
    };
    let after_cd = after_cd.trim_start();
    let rest = after_cd
        .strip_prefix(root)
        .or_else(|| {
            after_cd
                .strip_prefix('\'')
                .and_then(|s| s.strip_prefix(root))
                .and_then(|s| s.strip_prefix('\''))
        })
        .or_else(|| {
            after_cd
                .strip_prefix('"')
                .and_then(|s| s.strip_prefix(root))
                .and_then(|s| s.strip_prefix('"'))
        });
    let Some(rest) = rest else {
        return text;
    };
    let rest = rest
        .strip_prefix(std::path::is_separator)
        .unwrap_or(rest)
        .trim_start();
    rest.strip_prefix("&&")
        .or_else(|| rest.strip_prefix(';'))
        .map(str::trim_start)
        .filter(|s| !s.is_empty())
        .unwrap_or(text)
}

/// The first line of `text`, cut at `width` characters.
pub fn cut_line(text: &str, width: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    if line.chars().count() <= width && line.len() == text.len() {
        return line.to_owned();
    }
    line.chars().take(width - 1).collect::<String>() + "…"
}

/// The start of the first line of `text`, cut at `width` columns.
fn cut_columns(text: &str, width: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    let mut room = width;
    let fits = |c: char| {
        let units = if c.is_ascii() { 1 } else { 2 };
        room.checked_sub(units).is_some_and(|left| {
            room = left;
            true
        })
    };
    let start: String = line
        .chars()
        .take_while({
            let mut fits = fits;
            move |c| fits(*c)
        })
        .collect();
    if start.len() == line.len() {
        start
    } else {
        format!("{}…", start.trim_end())
    }
}

/// Keep the file extension and the start of the name visible in a narrow column.
fn short_name(text: &str, width: usize) -> String {
    let name = text.replace(char::is_control, " ");
    let units = |c: char| if c.is_ascii() { 1 } else { 2 };
    if name.chars().map(units).sum::<usize>() <= width {
        return name;
    }
    let mut room = width - 2;
    let mut start = String::new();
    for c in name.chars() {
        if room < width / 2 + units(c) {
            break;
        }
        start.push(c);
        room -= units(c);
    }
    let mut end = name.len();
    for (i, c) in name.char_indices().rev() {
        if room < units(c) {
            break;
        }
        end = i;
        room -= units(c);
    }
    format!("{start}…{}", &name[end..])
}
