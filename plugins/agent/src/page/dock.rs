//! The area above the composer: the plan, confirmations and the changed files.

use std::collections::HashMap;

use super::tools::status_name;
use super::*;
use crate::review::Change;

fn plan_node(ctx: &Ctx, state: &State) -> Option<Value> {
    let entries: &[PlanEntry] = state.items.iter().find_map(|item| match item {
        Item::Plan(entries) if !entries.is_empty() => Some(entries.as_slice()),
        _ => None,
    })?;
    let done = entries
        .iter()
        .filter(|entry| entry.status == "completed")
        .count();
    let title = ctx.format(
        UI_PLAN,
        &[
            ("done", &done.to_string()),
            ("total", &entries.len().to_string()),
        ],
    );
    let rows: Vec<Value> = entries
        .iter()
        .take(100)
        .map(|entry| {
            let text = clip(&entry.text, 300);
            let dim = entry.status == "completed";
            json!({"type": "box", "direction": "row", "gap": 4, "children": [
                icons::status(&entry.status, &status_name(ctx, &entry.status), None),
                {"type": "text", "spans": [{"text": text, "dim": dim}]},
            ]})
        })
        .collect();
    Some(json!({
        "type": "tabs",
        "kind": "accordion",
        "id": PLAN,
        "titles": [title],
        "selected": state.plan_open.then_some(0),
        "children": [{
            "type": "box",
            "id": "planlist",
            "maxHeight": PLAN_HEIGHT,
            "children": [inset(4, json!({"type": "box", "gap": 4, "children": rows}))],
        }],
    }))
}

/// A card with a question and its two buttons.
fn question(lines: Vec<Value>, yes: (String, bool), no: String) -> Value {
    let mut children = lines;
    children.push(json!({
        "type": "box",
        "direction": "row",
        "gap": 8,
        "children": [
            button("confirmyes".to_owned(), yes.0, yes.1),
            button("confirmno".to_owned(), no, false),
        ],
    }));
    json!({"type": "box", "id": "confirm", "style": "card", "gap": 8, "children": children})
}

/// The card that asks before a new chat, another agent or an opened chat drops a running reply
/// or queued messages.
fn leave_card(ctx: &Ctx, state: &State, leave: &Leave) -> Value {
    let lost: Vec<String> = [
        (state.prompting, CONFIRM_RUNNING),
        (
            !state.prompting && state.subagents_active(),
            CONFIRM_SUBAGENTS,
        ),
        (!state.queue.is_empty(), CONFIRM_QUEUED),
    ]
    .into_iter()
    .filter(|(shown, _)| *shown)
    .map(|(_, key)| ctx.tr(key))
    .collect();
    let lines = vec![json!({"type": "text", "text": lost.join(" · ")})];
    let yes = match leave {
        Leave::NewChat => ctx.tr(CONFIRM_STOP_NEW),
        Leave::Agent(id) => ctx.format(
            CONFIRM_STOP_SWITCH,
            &[("agent", &agents::find(&state.agents, id).name)],
        ),
        Leave::History(_) => ctx.tr(CONFIRM_STOP_OPEN),
    };
    question(lines, (yes, true), ctx.tr(UI_CANCEL))
}

/// The confirmation card that replaces the chat views, which is the one for a new chat.
pub(super) fn confirm_overlay(ctx: &Ctx, state: &State) -> Option<Value> {
    match &state.confirm {
        Some(Confirm::Leave(leave)) => Some(leave_card(ctx, state, leave)),
        _ => None,
    }
}

/// The confirmation card above the composer.
fn confirm_node(ctx: &Ctx, state: &State) -> Option<Value> {
    match state.confirm.as_ref()? {
        Confirm::Leave(leave) => Some(leave_card(ctx, state, leave)),
        Confirm::RejectAll => None,
    }
}

/// The shortest ends of the paths that tell them apart: the file name, and as many folders
/// before it as it takes when several files share it.
fn labels(paths: &[&str]) -> Vec<String> {
    let parts: Vec<Vec<&str>> = paths
        .iter()
        .map(|path| {
            path.split(['/', '\\'])
                .filter(|part| !part.is_empty())
                .collect()
        })
        .collect();
    let mut depth = vec![1usize; parts.len()];
    loop {
        let names: Vec<String> = parts
            .iter()
            .zip(&depth)
            .map(|(parts, depth)| parts[parts.len().saturating_sub(*depth)..].join("/"))
            .collect();
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for name in &names {
            *seen.entry(name).or_default() += 1;
        }
        let mut changed = false;
        for (at, name) in names.iter().enumerate() {
            if seen[name.as_str()] > 1 && depth[at] < parts[at].len() {
                depth[at] += 1;
                changed = true;
            }
        }
        if !changed {
            return names;
        }
    }
}

/// A changed file: its name with a mark for a new one and its line counts, which open the diff,
/// and the buttons that keep and reject it.
fn change_row(ctx: &Ctx, change: &Change, name: &str) -> Value {
    let mut spans = vec![span(short_name(name, FILE_WIDTH), None)];
    if change.created() {
        spans.push(json!({"text": format!("  {}", ctx.tr(UI_NEW_FILE)), "dim": true}));
    }
    if let Some((added, removed)) = change.counts() {
        spans.extend(count_spans(added, removed));
    }
    let action = |prefix: &str, key: &str, icon: &str| {
        compact(
            format!("{prefix}:{}", change.id),
            ctx.tr(key),
            icon,
            &change.shown,
        )
    };
    file_row(vec![
        icons::spacer(2, 1),
        json!({
            "type": "box",
            "id": format!("rn:{}", change.id),
            "click": true,
            "activate": true,
            "children": [{"type": "text", "spans": spans}],
        }),
        action("rk", UI_KEEP, "winc:check"),
        action("rr", UI_REJECT, CLOSE_ICON),
    ])
}

/// The changed files: one row for a single file, else an accordion that lists them.
fn review_node(ctx: &Ctx, state: &State) -> Option<Value> {
    let count = state.changes.len();
    let listed = &state.changes[..count.min(MAX_CHANGES)];
    let shown: Vec<&str> = listed.iter().map(|change| change.shown.as_str()).collect();
    let mut rows: Vec<Value> = match count {
        0 => return None,
        2.. if !state.changes_open => Vec::new(),
        _ => labels(&shown)
            .iter()
            .zip(listed)
            .map(|(name, change)| change_row(ctx, change, name))
            .collect(),
    };
    if count == 1 {
        return rows.pop();
    }
    let mut children = Vec::new();
    if state.changes_open {
        if count > MAX_CHANGES {
            let more = (count - MAX_CHANGES).to_string();
            rows.push(muted(ctx.format(UI_MORE_CHANGES, &[("count", &more)])));
        }
        children.push(json!({
            "type": "box",
            "id": "files",
            "maxHeight": REVIEW_HEIGHT,
            "gap": 2,
            "children": rows,
        }));
        children.push(if state.confirm == Some(Confirm::RejectAll) {
            let text = ctx.format(CONFIRM_REJECT_ALL, &[("count", &count.to_string())]);
            question(
                vec![json!({"type": "text", "text": text})],
                (ctx.tr(UI_REJECT), false),
                ctx.tr(UI_CANCEL),
            )
        } else {
            let all = |id: &str, key: &str, icon: &str| {
                json!({"type": "button", "id": id, "text": ctx.tr(key), "icon": icon})
            };
            file_row(vec![
                all("keepall", UI_KEEP_ALL, "winc:check"),
                all("rejectall", UI_REJECT_ALL, CLOSE_ICON),
            ])
        });
    }
    Some(json!({
        "type": "tabs",
        "kind": "accordion",
        "id": CHANGES,
        "titles": [ctx.format(UI_CHANGES, &[("count", &count.to_string())])],
        "selected": state.changes_open.then_some(0),
        "children": [{"type": "box", "gap": 8, "children": children}],
    }))
}

/// The plan, the confirmation and the changed files, above the composer.
pub(super) fn dock_node(ctx: &Ctx, state: &State) -> Value {
    let mut children: Vec<Value> = [
        plan_node(ctx, state),
        confirm_node(ctx, state),
        review_node(ctx, state),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !children.is_empty() {
        children.push(icons::spacer(1, VIEW_GAP - DOCK_GAP));
    }
    json!({"type": "box", "id": DOCK, "gap": DOCK_GAP, "children": children})
}
