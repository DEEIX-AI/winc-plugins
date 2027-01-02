//! The views that replace the chat and the composer: the agent picker and the chat history.

use super::*;
use crate::history::{self, Day};
use crate::state::HistoryEntry;

/// The horizontal inset of flush clickable rows so headers and empty states align with them.
const ROW_PAD: u32 = 8;

/// The top bar, the confirmation that may be open, and the view.
pub(super) fn view(ctx: &Ctx, state: &State, body: Vec<Value>) -> Value {
    let mut nodes = vec![head_node(ctx, state)];
    nodes.extend(confirm_overlay(ctx, state));
    nodes.extend(body);
    json!(nodes)
}

/// The past sessions in place of the chat.
pub(super) fn history_nodes(ctx: &Ctx, state: &State) -> Value {
    view(ctx, state, vec![history_node(ctx, state)])
}

/// What the subagent `at` does in place of the chat.
pub(super) fn subagent_nodes(ctx: &Ctx, state: &State, at: usize) -> Value {
    view(
        ctx,
        state,
        vec![
            json!({"type": "box", "gap": 6, "children": [
                subagent_bar(ctx, state, at),
                {"type": "separator", "bleed": true},
            ]}),
            chat_node(ctx, state),
        ],
    )
}

fn entry_title(ctx: &Ctx, state: &State, entry: &HistoryEntry) -> String {
    if let Some(name) = state.memory.name(&state.provider, &entry.id) {
        return name.to_owned();
    }
    let cleaned = history::title_of(&entry.title);
    if cleaned.is_empty() {
        ctx.tr(UI_UNTITLED)
    } else {
        cleaned
    }
}

/// The last part of the path of a folder.
fn folder_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed)
}

/// A past session: a row with the title and the muted folder and relative time on the line below,
/// and beside it the buttons that rename and delete, in the columns of the top bar. The row of the
/// open one is selected. The question before a chat is deleted takes the place of both.
fn entry_node(ctx: &Ctx, state: &State, at: usize) -> Value {
    let entry = &state.history[at];
    let title = cut_line(&entry_title(ctx, state, entry), 72);
    if matches!(&state.confirm, Some(Confirm::DeleteChat(id)) if *id == entry.id) {
        let text = ctx.format(CONFIRM_DELETE_CHAT, &[("title", &title)]);
        return question(
            vec![json!({"type": "text", "text": text})],
            (ctx.tr(UI_DELETE), false),
            ctx.tr(UI_CANCEL),
        );
    }
    let mut spans = vec![span(title, None)];
    let folder = entry.folder.as_deref().map(folder_name).unwrap_or_default();
    let ago = history::ago(ctx, entry.time);
    let notes = [folder, &ago].into_iter().filter(|note| !note.is_empty());
    let notes = notes.collect::<Vec<_>>().join(" · ");
    if !notes.is_empty() {
        spans.push(json!({"text": format!("\n{notes}"), "dim": true}));
    }
    let row = json!({
        "type": "box",
        "id": format!("hs:{at}"),
        "style": "flush",
        "click": true,
        "activate": true,
        "selected": state.session.as_deref() == Some(entry.id.as_str()),
        "children": [{"type": "text", "spans": spans}],
    });
    let id = format!("hr:{at}");
    let mut children = vec![row, icon_button(&id, ctx.tr(UI_RENAME), RENAME_ICON, false)];
    if history::deletes(state) {
        let id = format!("hd:{at}");
        children.push(disabled(
            icon_button(&id, ctx.tr(UI_DELETE), "winc:delete", false),
            ctx.chats().holds(&entry.id),
        ));
    }
    json!({"type": "box", "direction": "row", "gap": 4, "children": children})
}

fn history_node(ctx: &Ctx, state: &State) -> Value {
    let mut children = Vec::new();
    let mut centered = false;
    if let Some(entry) = state.history_detail.and_then(|at| state.history.get(at)) {
        let mut back = subtle_button("historyback".to_owned(), ctx.tr(UI_BACK_TO_HISTORY));
        back["icon"] = json!(BACK_ICON);
        children.push(json!({"type": "box", "direction": "row", "children": [back]}));
        children.push(tone("warning", ctx.tr(NOTICE_NO_RESUME)));
        children.push(bold(entry_title(ctx, state, entry)));
    } else if state.history_loading || state.history.is_empty() {
        centered = true;
        let agent = agents::find(&state.agents, &state.provider);
        let label = if state.history_loading {
            UI_LOADING
        } else {
            UI_NO_HISTORY
        };
        children.push(json!({
            "type": "box",
            "gap": 12,
            "align": "center",
            "children": [icons::background(&agent), muted(ctx.tr(label))],
        }));
    } else {
        let now = history::now();
        let offset = history::local_offset();
        let mut groups = 0usize;
        for (day, key) in [
            (Day::Today, UI_TODAY),
            (Day::Yesterday, UI_YESTERDAY),
            (Day::Earlier, UI_EARLIER),
        ] {
            let members: Vec<usize> = (0..state.history.len())
                .filter(|at| history::day_of(now, state.history[*at].time, offset) == day)
                .collect();
            if members.is_empty() {
                continue;
            }
            if groups > 0 {
                children.push(icons::spacer(1, 6));
            }
            groups += 1;
            children.push(inset(ROW_PAD, muted(ctx.tr(key))));
            children.extend(members.into_iter().map(|at| entry_node(ctx, state, at)));
        }
    }
    let mut node =
        json!({"type": "box", "id": HISTORY, "grow": true, "gap": 2, "children": children});
    if centered {
        node["align"] = json!("center");
    }
    node
}

/// What an entry of the picker shows.
struct Entry<'a> {
    agent: &'a AgentInfo,
    label: String,
    /// The dim text behind the label. It is empty for an agent that needs no remark.
    note: String,
    /// Whether a check marks the entry as the current agent.
    check: bool,
    selected: bool,
    /// Controls at the right end of the row.
    trailing: Vec<Value>,
}

/// An agent of the picker. The row is one click target of equal height: the icon, the name with
/// its remark and at the right the controls. Without box clicks it is a button.
fn agent_row(ctx: &Ctx, entry: Entry) -> Value {
    let Entry {
        agent,
        label,
        note,
        check,
        selected,
        trailing,
    } = entry;
    let id = format!("pick:{}", agent.id);
    if !winc::supports(&ctx.host, winc::REV_CLICK) {
        let mut children =
            vec![json!({"type": "button", "id": id, "icon": agent.icon, "text": label})];
        if check {
            children.push(icons::status("completed", &agent.name, Some(&id)));
        }
        children.extend(trailing);
        return json!({"type": "box", "direction": "row", "gap": 6, "children": children});
    }
    let mut spans = vec![span(label, None)];
    if !note.is_empty() {
        spans.push(json!({"text": format!("  {note}"), "dim": true}));
    }
    let mut children = vec![
        icons::agent_small(agent),
        json!({"type": "text", "spans": spans}),
    ];
    if check {
        children.push(icons::mark("completed", &ctx.tr(UI_CURRENT)));
    }
    children.extend(trailing);
    json!({
        "type": "box",
        "id": id,
        "click": true,
        "selected": selected,
        "direction": "row",
        "gap": 8,
        "children": children,
    })
}

/// The remark behind the name of an agent. Only what this machine can know is said: the cache of
/// the agents is on the host for an SSH folder, so nothing is said there.
fn remark(ctx: &Ctx, state: &State, agent: &AgentInfo) -> String {
    let remote = state
        .workspace
        .as_ref()
        .is_some_and(|place| place.host.is_some());
    match agent.readiness().filter(|_| !remote) {
        Some(Readiness::Cached | Readiness::OnPath) if !state.chosen(&agent.id) => {
            ctx.tr(UI_INSTALLED)
        }
        Some(Readiness::NeedsNode) if !state.chosen(&agent.id) => {
            ctx.format(UI_NEEDS, &[("program", "Node.js")])
        }
        Some(Readiness::NeedsNpm) if !state.chosen(&agent.id) => {
            ctx.format(UI_NEEDS, &[("program", "npm")])
        }
        _ => String::new(),
    }
}

/// Whether the highlight is drawn. It follows the keys of the search box.
fn marked(ctx: &Ctx, state: &State, agent: &AgentInfo) -> bool {
    let choices = picker::choices(state);
    let at = state.picker_at.min(choices.len().saturating_sub(1));
    winc::supports(&ctx.host, winc::REV_KEYS) && choices.get(at).is_some_and(|c| c.id == agent.id)
}

fn picker_list(ctx: &Ctx, state: &State) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    let mut used = false;
    for agent in picker::choices(state) {
        if agent.id == agents::CUSTOM_NEW {
            continue;
        }
        let was_used = std::mem::replace(&mut used, picker::used(state, agent));
        if was_used && !used {
            rows.push(json!({"type": "separator"}));
        }
        let trailing = agents::is_custom(&agent.id).then(|| {
            icon_button(
                &format!("customedit:{}", agent.id),
                ctx.tr(UI_CUSTOM_EDIT),
                "winc:configure",
                false,
            )
        });
        rows.push(agent_row(
            ctx,
            Entry {
                agent,
                label: agent.name.clone(),
                note: remark(ctx, state, agent),
                check: state.chosen(&agent.id),
                selected: marked(ctx, state, agent),
                trailing: trailing.into_iter().collect(),
            },
        ));
    }
    if rows.is_empty() {
        rows.push(inset(ROW_PAD, muted(ctx.tr(UI_NO_MATCHES))));
    }
    json!({"type": "box", "id": LIST, "grow": true, "gap": 2, "children": rows})
}

/// The entry that adds a custom agent, which stays below the divider.
fn custom_entry(ctx: &Ctx, state: &State) -> Value {
    let custom = agents::find(&state.agents, agents::CUSTOM_NEW);
    let row = agent_row(
        ctx,
        Entry {
            label: custom.name.clone(),
            note: String::new(),
            check: false,
            selected: marked(ctx, state, &custom),
            trailing: Vec::new(),
            agent: &custom,
        },
    );
    json!({"type": "box", "id": CUSTOM_ENTRY, "children": [row]})
}

/// The entry that shows the MCP servers.
fn servers_entry(ctx: &Ctx) -> Value {
    json!({
        "type": "box",
        "id": "mcp",
        "click": true,
        "direction": "row",
        "gap": 8,
        "children": [icons::servers(), {"type": "text", "text": ctx.tr(MCP_SERVERS)}],
    })
}

/// The nodes of the picker that depend on the search and the highlight, with their ids.
pub fn picker_parts(ctx: &Ctx, state: &State) -> [(String, Value); 2] {
    [
        (LIST.to_owned(), picker_list(ctx, state)),
        (CUSTOM_ENTRY.to_owned(), custom_entry(ctx, state)),
    ]
}

/// The search box of the picker. With keys, Up and Down move the highlight, Enter picks the
/// highlighted agent and Escape goes back to the chat.
fn picker_search(ctx: &Ctx, state: &State) -> Value {
    let mut node = json!({
        "type": "input",
        "id": FILTER,
        "placeholder": ctx.tr(UI_FILTER),
        "value": state.filter,
    });
    if winc::supports(&ctx.host, winc::REV_KEYS) {
        node["keys"] = json!(["up", "down", "enter", "escape"]);
    }
    node
}

/// Only the agents scroll. The entry that adds one stays below the divider for every filter.
pub(super) fn picker_nodes(ctx: &Ctx, state: &State) -> Value {
    let [list, custom] = picker_parts(ctx, state);
    view(
        ctx,
        state,
        vec![
            picker_search(ctx, state),
            list.1,
            json!({"type": "separator", "bleed": true}),
            json!({"type": "box", "gap": 2, "children": [custom.1, servers_entry(ctx)]}),
        ],
    )
}
