//! The area above the composer: the plan, confirmations and the changed files.

use std::collections::HashMap;

use super::tools::status_name;
use super::*;
use crate::review::Change;

fn plan_node(ctx: &Ctx, state: &State) -> Option<Value> {
    let plan = state.items.iter().rev().find_map(|item| match item {
        Item::Plan(plan) if !plan.entries.is_empty() || plan.content.is_some() => Some(plan),
        _ => None,
    })?;
    let (title, rows): (String, Vec<Value>) = if let Some(content) = &plan.content {
        let rows = content
            .lines()
            .filter(|line| !line.trim().is_empty())
            .take(100)
            .map(|line| json!({"type": "text", "text": clip(line, 300)}))
            .collect();
        (ctx.tr(UI_PLAN_DOCUMENT), rows)
    } else {
        let entries = &plan.entries;
        let total = entries.len();
        let done = entries
            .iter()
            .filter(|entry| entry.status == "completed")
            .count();
        let pct = (done * 100) / total.max(1);
        let base = ctx.format(
            UI_PLAN,
            &[("done", &done.to_string()), ("total", &total.to_string())],
        );
        let active = state.working();
        let rows = entries
            .iter()
            .take(100)
            .map(|entry| {
                let text = clip(&entry.text, 300);
                let done = entry.status == "completed";
                let label = status_name(ctx, &entry.status);
                let icon = icons::plan_status(&entry.status, active, &label);
                json!({"type": "box", "direction": "row", "gap": 6, "children": [
                    icon,
                    {"type": "text", "spans": [{"text": text, "dim": done, "strike": done}]},
                ]})
            })
            .collect();
        (format!("{base} · {pct}%"), rows)
    };
    let mut children = Vec::new();
    if state.plan_open && slash::shown(state).is_empty() {
        children.push(json!({
            "type": "box",
            "id": "planlist",
            "float": "above",
            "maxHeight": PLAN_HEIGHT,
            "gap": 6,
            "children": rows,
        }));
    }
    children.push(json!({
        "type": "tabs",
        "kind": "disclosure",
        "id": PLAN,
        "titles": [title],
        "selected": state.plan_open.then_some(0),
        "children": [{"type": "box", "gap": 0, "children": []}],
    }));
    Some(json!({"type": "box", "gap": 0, "children": children}))
}

/// A card with a question and its two buttons.
pub(super) fn question(lines: Vec<Value>, yes: (String, bool), no: String) -> Value {
    let mut children = lines;
    children.push(json!({
        "type": "box",
        "direction": "row",
        "gap": 8,
        "children": [
            button("confirmyes".to_owned(), yes.0, yes.1),
            subtle_button("confirmno".to_owned(), no),
        ],
    }));
    json!({"type": "box", "id": "confirm", "style": "card", "gap": 8, "children": children})
}

/// The card that asks before a closed chat drops a running reply or queued messages.
fn close_card(ctx: &Ctx, state: &State) -> Value {
    let lost: Vec<String> = [
        (state.busy(), CONFIRM_RUNNING),
        (!state.busy() && state.subagents_active(), CONFIRM_SUBAGENTS),
        (!state.queue.is_empty(), CONFIRM_QUEUED),
    ]
    .into_iter()
    .filter(|(shown, _)| *shown)
    .map(|(_, key)| ctx.tr(key))
    .collect();
    // The reply may have ended since the question was asked.
    let lines = (!lost.is_empty())
        .then(|| json!({"type": "text", "text": lost.join(" · ")}))
        .into_iter()
        .collect();
    question(lines, (ctx.tr(UI_CLOSE_CHAT), true), ctx.tr(UI_CANCEL))
}

/// The confirmation card that replaces the chat views, which is the one for closing the chat.
pub(super) fn confirm_overlay(ctx: &Ctx, state: &State) -> Option<Value> {
    match &state.confirm {
        Some(Confirm::CloseChat) => Some(close_card(ctx, state)),
        _ => None,
    }
}

/// The confirmation card above the composer.
fn confirm_node(ctx: &Ctx, state: &State) -> Option<Value> {
    match state.confirm.as_ref()? {
        Confirm::CloseChat => Some(close_card(ctx, state)),
        Confirm::RejectAll | Confirm::DeleteChat(_) => None,
        Confirm::RemoveCustom => {
            let name = state
                .memory
                .custom(&state.custom_draft.as_ref()?.id)?
                .label();
            let text = ctx.format(CONFIRM_REMOVE_CUSTOM, &[("name", &name)]);
            Some(question(
                vec![json!({"type": "text", "text": text})],
                (ctx.tr(UI_REMOVE), false),
                ctx.tr(UI_CANCEL),
            ))
        }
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
        json!({
            "type": "box",
            "id": format!("rn:{}", change.id),
            "style": "flush",
            "click": true,
            "activate": true,
            "children": [{"type": "text", "spans": spans}],
        }),
        action("rk", UI_KEEP, "winc:check"),
        action("rr", UI_REJECT, CLOSE_ICON),
    ])
}

/// The changed files: one row for a single file, else a collapsible summary with inline keep/reject
/// actions and total line counts.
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
    let (mut total_add, mut total_del) = (0usize, 0usize);
    for change in &state.changes {
        if let Some((a, r)) = change.counts() {
            total_add += a;
            total_del += r;
        }
    }
    let mut title = ctx.format(UI_CHANGES, &[("count", &count.to_string())]);
    if total_add > 0 || total_del > 0 {
        if total_add > 0 {
            title.push_str(&format!("  +{total_add}"));
        }
        if total_del > 0 {
            title.push_str(&format!("  -{total_del}"));
        }
    }
    let mut out = Vec::new();
    if state.changes_open && slash::shown(state).is_empty() {
        if count > MAX_CHANGES {
            let more = (count - MAX_CHANGES).to_string();
            rows.push(muted(ctx.format(UI_MORE_CHANGES, &[("count", &more)])));
        }
        out.push(json!({
            "type": "box",
            "id": "files",
            "float": "above",
            "maxHeight": REVIEW_HEIGHT,
            "gap": 2,
            "children": rows,
        }));
    }
    if state.confirm == Some(Confirm::RejectAll) {
        let text = ctx.format(CONFIRM_REJECT_ALL, &[("count", &count.to_string())]);
        out.push(question(
            vec![json!({"type": "text", "text": text})],
            (ctx.tr(UI_REJECT), false),
            ctx.tr(UI_CANCEL),
        ));
    } else {
        out.push(json!({
            "type": "box",
            "direction": "row",
            "gap": 6,
            "children": [
                {
                    "type": "tabs",
                    "kind": "disclosure",
                    "id": CHANGES,
                    "titles": [title],
                    "selected": state.changes_open.then_some(0),
                    "children": [{"type": "box", "gap": 0, "children": []}],
                },
                button("keepall".to_owned(), ctx.tr(UI_KEEP_ALL), false),
                subtle_button("rejectall".to_owned(), ctx.tr(UI_REJECT_ALL)),
            ],
        }));
    }
    Some(json!({"type": "box", "gap": 0, "children": out}))
}

/// The plan, confirmation, changed files and queued messages, above the composer.
pub(super) fn dock_node(ctx: &Ctx, state: &State) -> Value {
    let sections: Vec<Value> = [
        plan_node(ctx, state),
        confirm_node(ctx, state),
        review_node(ctx, state),
        composer::queue_card(ctx, state),
    ]
    .into_iter()
    .flatten()
    .collect();
    if sections.is_empty() {
        return json!({"type": "box", "id": DOCK, "children": []});
    }
    json!({
        "type": "box",
        "id": DOCK,
        "gap": 0,
        "children": [
            {"type": "box", "gap": 4, "children": sections},
            icons::spacer(1, DOCK_GAP),
        ],
    })
}
