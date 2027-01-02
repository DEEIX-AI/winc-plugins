//! The conversation: messages, thoughts, tool calls, notices and the queue.

use super::*;

/// Whether the chat has no message, sent or queued. A notice alone leaves it empty.
pub(super) fn chat_empty(state: &State) -> bool {
    // The notice of a session that goes on without its messages has the tone "info".
    let notice = |item: &Item| matches!(item, Item::Notice { tone, .. } if *tone != "info");
    state.items.iter().all(notice) && state.queue.is_empty()
}

/// Whether the chat is empty and no past one is about to open in it.
pub fn unused(state: &State) -> bool {
    chat_empty(state) && state.resume.is_none()
}

/// Whether something shows above the composer: a plan, a confirmation, changed files or the
/// list of commands.
fn dock_busy(state: &State) -> bool {
    state.confirm.is_some()
        || !state.changes.is_empty()
        || !state.queue.is_empty()
        || state
            .items
            .iter()
            .any(|item| matches!(item, Item::Plan(entries) if !entries.is_empty()))
        || !slash::shown(state).is_empty()
}

/// Whether the chat is empty while the dock has content. The chat then gives up the room of its
/// sentence and keeps only what the connection state needs.
pub(super) fn chat_compact(state: &State) -> bool {
    chat_empty(state) && dock_busy(state)
}

/// Whether the centre view is part of the thread.
pub(super) fn center_shown(state: &State) -> bool {
    state.phase != Phase::Ready
        || (chat_empty(state) && !chat_compact(state))
        || custom_setup_shown(state)
}

/// The most bytes a character takes in UTF-8.
const MAX_CHAR_BYTES: usize = 4;

fn tool_size(tool: &Tool) -> usize {
    let content: usize = tool
        .content
        .iter()
        .map(|content| match content {
            Content::Text(text) => text.len().min(MAX_TOOL_TEXT),
            Content::Diff { .. } if tool.open => MAX_NODE_TEXT * MAX_CHAR_BYTES + 100,
            Content::Diff { .. } => 100,
            Content::Terminal(_) => MAX_TOOL_TEXT,
        })
        .sum();
    let command = tool
        .command
        .as_deref()
        .map_or(0, |cmd| cmd.len().min(MAX_NODE_TEXT));
    tool.title.len().min(MAX_NODE_TEXT) + command + content + 400
}

/// The end of the part of the chat that is shown.
fn shown_end(state: &State) -> usize {
    let len = state.shown_items().len();
    state.shown_end.map_or(len, |end| end.min(len))
}

/// Whether the concise view leaves the entry out: a thought, or a tool call that asks nothing.
fn left_out(state: &State, item: &Item) -> bool {
    state.concise()
        && match item {
            Item::Thought { .. } => true,
            Item::Tool(at) => (state.tools.get(*at)).is_none_or(|tool| tool.prompt.is_none()),
            _ => false,
        }
}

/// The index of the oldest entry that fits in the page together with the entries up to `end`.
fn first_visible(state: &State, end: usize) -> usize {
    let (mut bytes, mut lines, mut entries) = (0, 0, 0);
    for (at, item) in state.shown_items()[..end].iter().enumerate().rev() {
        if left_out(state, item) {
            continue;
        }
        entries += 1;
        let (size, count) = match item {
            Item::User(text) | Item::Notice { text, .. } => (text.len(), 2),
            Item::Agent { text, .. } | Item::Thought { text, .. } => (
                text.len().min(MAX_BYTES),
                text.lines().filter(|line| !line.trim().is_empty()).count() + 1,
            ),
            Item::Tool(index) => state
                .tools
                .get(*index)
                .map_or((0, 1), |tool| (tool_size(tool), 8)),
            Item::Subagent(_) => (600, 2),
            Item::Task { text, .. } => (text.len(), 1),
            Item::Context(labels) => (labels.iter().map(String::len).sum(), 1),
            Item::Image { .. } => (0, IMAGE_LINES),
            Item::Plan(_) => (0, 0),
            Item::Compaction { summary, .. } => (summary.len().min(MAX_TEXT), 1),
        };
        let last = entries == 1;
        let over = bytes + size > MAX_BYTES || lines + count > MAX_LINES || entries > MAX_ITEMS;
        if over && !last {
            return at + 1;
        }
        bytes += size;
        lines += count;
    }
    0
}

/// Shows the part of the chat before the one that is shown, from its end.
pub fn show_earlier(ctx: &Ctx) {
    {
        let mut state = ctx.lock();
        let first = first_visible(&state, shown_end(&state));
        if first == 0 {
            return;
        }
        state.shown_end = Some(first);
    }
    render(ctx);
    winc::reveal(&ctx.host, LATEST);
}

/// Shows the newest part of the chat again.
pub fn show_latest(ctx: &Ctx) {
    {
        let mut state = ctx.lock();
        state.shown_end = None;
        state.question = None;
    }
    render(ctx);
}

/// Whether the entry is a question of the user and not a notice of the agent.
fn question(item: &Item) -> bool {
    match item {
        Item::User(text) => !text.is_empty() && crate::background::nth(text, 0).is_none(),
        _ => false,
    }
}

/// Whether the chat has a question.
pub(super) fn asked(state: &State) -> bool {
    state.items.iter().any(question)
}

/// The end of the last part of the chat that holds the entry `at`.
fn end_with(state: &State, at: usize) -> usize {
    let (mut low, mut high) = (at + 1, state.items.len());
    while low < high {
        let end = (low + high).div_ceil(2);
        if first_visible(state, end) <= at {
            low = end;
        } else {
            high = end - 1;
        }
    }
    low
}

/// Shows the question before the one shown last, first the newest one and after the oldest one
/// the newest again.
pub fn show_question(ctx: &Ctx) {
    let at = {
        let mut state = ctx.lock();
        let before = |end: usize| state.items[..end].iter().rposition(question);
        let len = state.items.len();
        let last = state.question.filter(|at| *at < len);
        let Some(at) = last.and_then(before).or_else(|| before(len)) else {
            return;
        };
        state.question = Some(at);
        let end = end_with(&state, at);
        state.shown_end = (end < len).then_some(end);
        at
    };
    render(ctx);
    winc::reveal_top(&ctx.host, &question_id(at));
}

fn question_id(at: usize) -> String {
    format!("q{at}")
}

/// The conversation and connection status.
pub(super) fn chat_node(ctx: &Ctx, state: &State) -> Value {
    let end = shown_end(state);
    let first = first_visible(state, end);
    let mut children = Vec::new();
    if first > 0 {
        children
            .push(json!({"type": "link", "id": "earlier", "text": ctx.tr(UI_EARLIER_MESSAGES)}));
    }
    let items = &state.shown_items()[first..end];
    let mut at = 0;
    // Whether the last child is a timeline activity group (thoughts, tool calls, subagents),
    // keeping every activity row at a uniform tight vertical rhythm.
    let mut calls = false;
    while let Some(item) = items.get(at) {
        let index = first + at;
        at += 1;
        if left_out(state, item) {
            continue;
        }
        let row = match item {
            Item::Tool(at) => match state.tools.get(*at) {
                Some(tool) => Some(tool_node(ctx, state, *at, tool)),
                None => continue,
            },
            Item::Subagent(at) => Some(subagent_row(ctx, state, *at)),
            Item::Thought { id, text, .. } => {
                if text.trim().is_empty() {
                    continue;
                }
                text_node(ctx, state, *id)
            }
            _ => None,
        };
        if let Some(node) = row {
            let known = children.last_mut().filter(|_| calls);
            match known.and_then(|calls| calls["children"].as_array_mut()) {
                Some(rows) => rows.push(node),
                None => children.push(json!({"type": "box", "gap": 2, "children": [node]})),
            }
            calls = true;
            continue;
        }
        if matches!(
            item,
            Item::User(_) | Item::Context(_) | Item::Image { user: true, .. }
        ) {
            let mut inside = Vec::new();
            let mut tasks = Vec::new();
            if let Item::User(text) = item {
                match message_parts(ctx, index, text) {
                    Some(parts) => {
                        (inside, tasks) = parts
                            .into_iter()
                            .partition(|part| part["type"] == "markdown");
                    }
                    None if text.is_empty() => {}
                    None => inside.push(json!({"type": "text", "text": clip(text, MAX_TEXT)})),
                }
            } else {
                at -= 1;
            }
            while let Some(part) = items.get(at) {
                match part {
                    Item::Context(labels) => inside.push(json!({
                        "type": "text",
                        "mono": true,
                        "muted": true,
                        "text": cut(&labels.join("  ·  "), MAX_TEXT),
                    })),
                    Item::Image {
                        pic, user: true, ..
                    } => inside.push(message_image(ctx, state, pic, true)),
                    _ => break,
                }
                at += 1;
            }
            if !inside.is_empty() {
                let mut node =
                    json!({"type": "box", "style": "card", "gap": 6, "children": inside});
                if question(item) {
                    node["id"] = json!(question_id(index));
                }
                children.push(node);
            }
            // The reports of background tasks are not from the user.
            children.extend(tasks);
            calls = false;
            continue;
        }
        children.push(match item {
            Item::Agent { text, .. } if text.trim().is_empty() => continue,
            Item::Task { text, .. } if text.trim().is_empty() => continue,
            Item::Agent { id, .. } | Item::Task { id, .. } | Item::Compaction { id, .. } => {
                match text_node(ctx, state, *id) {
                    Some(node) => node,
                    None => continue,
                }
            }
            Item::Image { pic, .. } => message_image(ctx, state, pic, false),
            Item::User(_)
            | Item::Context(_)
            | Item::Tool(_)
            | Item::Subagent(_)
            | Item::Thought { .. }
            | Item::Plan(_) => continue,
            Item::Notice {
                text,
                tone: "muted",
            } => muted(clip(text, MAX_TEXT)),
            Item::Notice { text, tone } => {
                json!({"type": "text", "tone": tone, "text": clip(text, MAX_TEXT)})
            }
        });
        calls = false;
    }
    if end < state.shown_items().len() {
        children.push(json!({"type": "link", "id": LATEST, "text": ctx.tr(UI_LATEST_MESSAGES)}));
    }
    // The requests of the other sessions wait here too.
    let asking = state.tools.iter().enumerate();
    children.extend(
        asking
            .filter(|(_, tool)| tool.prompt.is_some() && tool.owner != state.viewing)
            .map(|(at, tool)| tool_node(ctx, state, at, tool)),
    );
    children.extend(state.questions.iter().map(|asked| ask_node(ctx, asked)));
    let root = state.viewing.is_none();
    if let Some(at) = state.viewing {
        let error = state.subagents[at].error.as_deref();
        children.extend(error.map(|error| tone("error", clip(error, MAX_TEXT))));
    } else {
        if working_line(state) {
            children.push(thinking_node(ctx, state));
        }
        if center_shown(state) {
            children.push(center_node(ctx, state));
        }
    }
    let mut node = json!({
        "type": "box",
        "id": chat_id(state),
        "grow": true,
        "anchor": "end",
        "gap": 10,
        "children": children,
    });
    if root && composer_writable(state) {
        node["drop"] = json!(true);
    }
    if root && chat_empty(state) && !chat_compact(state) && !custom_setup_shown(state) {
        node["align"] = json!("center");
    }
    node
}

/// The id of the box with the entries. Each view has its own, so each starts at its end.
pub(super) fn chat_id(state: &State) -> String {
    match state.viewing {
        Some(at) => format!("{CHAT}{}-{at}", state.chat),
        None => format!("{CHAT}{}", state.chat),
    }
}

/// Whether the working line shows at the end of the chat.
pub fn working_line(state: &State) -> bool {
    let row = state.tool_active() || streaming_thought(state).is_some();
    state.prompting && state.waiting().is_none() && (state.concise() || !row)
}

/// The tool call that the concise view names while the agent works: the last one of the turn that
/// runs, else the one that came last.
fn current_step(state: &State) -> Option<&Tool> {
    if !state.concise() {
        return None;
    }
    let turn = state.tools.get(state.turn_tools..).unwrap_or_default();
    let mut running = turn.iter().rev();
    running
        .find(|tool| tool.owner.is_none() && tool.status == "in_progress")
        .or_else(|| match state.items.last() {
            Some(Item::Tool(at)) => state.tools.get(*at),
            _ => None,
        })
}

/// The id of the thought that is still streaming: the last entry while the session works. The
/// concise view shows none.
fn streaming_thought(state: &State) -> Option<u64> {
    if state.concise() {
        return None;
    }
    match state.shown_items().last() {
        Some(Item::Thought { id, text, .. }) if state.shown_active() && !text.trim().is_empty() => {
            Some(*id)
        }
        _ => None,
    }
}

/// The title of the thought `id`: the word with moving dots while it streams, else a label for
/// a finished thought.
fn thought_title(ctx: &Ctx, state: &State, id: u64) -> String {
    if streaming_thought(state) == Some(id) {
        format!("{}{}", ctx.tr(UI_THOUGHT_ACTIVE), ".".repeat(state.dots))
    } else {
        ctx.tr(UI_THOUGHT)
    }
}

/// Whether a line of the chat shows moving dots (a streaming thought title).
pub fn animating(ctx: &Ctx, state: &State) -> bool {
    !overlay(state) && streaming_thought(state).is_some() && ctx.shows(state)
}

/// The id and the new node of the line that shows moving dots.
pub fn tick_node(ctx: &Ctx, state: &State) -> Option<(String, Value)> {
    streaming_thought(state)
        .and_then(|id| text_node(ctx, state, id))
        .map(|node| (node_id(&node), node))
}

/// The working line: Winc's native 60fps ring spinner beside a calm muted label, aligned with
/// timeline rows and disclosures.
pub(super) fn thinking_node(ctx: &Ctx, state: &State) -> Value {
    let text = match current_step(state) {
        Some(tool) => step_node(state, tool),
        None => muted(ctx.tr(UI_THINKING)),
    };
    json!({
        "type": "box",
        "id": THINKING,
        "style": "flush",
        "direction": "row",
        "gap": 6,
        "children": [
            {"type": "progress", "kind": "spinner"},
            text,
        ],
    })
}

/// The node of the message or thought `id` of the session that is shown.
pub(super) fn text_node(ctx: &Ctx, state: &State, id: u64) -> Option<Value> {
    let mut items = state.shown_items().iter().enumerate();
    items.find_map(|(index, item)| match item {
        Item::Agent { id: at, text, .. } if *at == id => {
            let mut node = match message_parts(ctx, index, text) {
                Some(parts) => json!({"type": "box", "gap": 10, "children": parts}),
                None => json!({"type": "markdown", "source": clip(text, MAX_REPLY)}),
            };
            node["id"] = json!(format!("a{id}"));
            Some(node)
        }
        Item::Thought {
            id: at, text, open, ..
        } if *at == id && !state.concise() => Some(json!({
            "type": "tabs",
            "kind": "disclosure",
            "id": format!("t{id}"),
            "titles": [thought_title(ctx, state, id)],
            "selected": open.then_some(0),
            "children": [muted(clip(text, MAX_TEXT))],
        })),
        Item::Task {
            id: at, text, open, ..
        } if *at == id => Some(json!({
            "type": "tabs",
            "kind": "disclosure",
            "id": format!("t{id}"),
            "titles": [ctx.tr(UI_TASK)],
            "selected": open.then_some(0),
            "children": [muted(clip(text, MAX_TEXT))],
        })),
        Item::Compaction {
            id: at,
            status,
            error,
            summary,
            open,
            ..
        } if *at == id => {
            let line = compaction_line(ctx, status, error.as_deref());
            let summary = summary.trim();
            Some(if summary.is_empty() {
                muted(line)
            } else {
                json!({
                    "type": "tabs",
                    "kind": "disclosure",
                    "id": format!("t{id}"),
                    "titles": [line],
                    "selected": open.then_some(0),
                    "children": [{"type": "markdown", "source": clip(summary, MAX_TEXT)}],
                })
            })
        }
        _ => None,
    })
}

/// The line that a compaction shows while it runs and once it ends.
fn compaction_line(ctx: &Ctx, status: &str, error: Option<&str>) -> String {
    match status {
        "completed" => ctx.tr(COMPACTION_DONE),
        "failed" => {
            let base = ctx.tr(COMPACTION_FAILED);
            match error {
                Some(error) => format!("{base}: {error}"),
                None => base,
            }
        }
        "cancelled" => ctx.tr(COMPACTION_CANCELLED),
        _ => ctx.tr(COMPACTION_RUNNING),
    }
}
