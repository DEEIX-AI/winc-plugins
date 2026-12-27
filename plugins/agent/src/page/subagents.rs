//! The card of a subagent in the chat and the header bar of its dedicated view.

use super::tools::status_name;
use super::*;
use crate::subagents::Subagent;

/// The name of a subagent in one line.
pub(super) fn subagent_name(ctx: &Ctx, sub: &Subagent) -> String {
    let names = [&sub.title, &sub.description];
    let name = names
        .into_iter()
        .flatten()
        .find_map(|name| name.lines().map(str::trim).find(|line| !line.is_empty()));
    name.map_or_else(|| ctx.tr(UI_SUBAGENT), str::to_owned)
}

/// The icon of the state of the work. A failure has its reason as the tooltip.
fn status_node(ctx: &Ctx, sub: &Subagent, click: Option<&str>) -> Value {
    let name = status_name(ctx, sub.status);
    let tip = sub.error.as_deref().unwrap_or(&name);
    icons::status(sub.status, clip(tip, 500), click)
}

/// The title of the last thing that a subagent has started.
fn latest_step(ctx: &Ctx, state: &State, sub: &Subagent) -> Option<String> {
    sub.items.iter().rev().find_map(|item| match item {
        Item::Tool(at) => state
            .tools
            .get(*at)
            .map(|tool| relative(state, &tool.title))
            .filter(|title| !title.trim().is_empty()),
        Item::Subagent(at) => Some(subagent_name(ctx, &state.subagents[*at])),
        _ => None,
    })
}

/// The interactive card of a subagent in the thread, matching the dedicated subagent design:
/// robot icon, bold title, live status indicator, muted "View" hint, and latest active step below.
pub(super) fn subagent_row(ctx: &Ctx, state: &State, at: usize) -> Value {
    let sub = &state.subagents[at];
    let name = subagent_name(ctx, sub);
    let id = format!("sa:{at}");
    let click = Some(id.as_str());
    let mut tip = name.clone();
    if let Some(description) = &sub.description
        && *description != name
    {
        tip = format!("{name}\n{description}");
    }
    let title_span = match sub.status == "failed" {
        true => json!({"text": cut_line(&name, TOOL_WIDTH), "bold": true, "colour": "ansi:red"}),
        false => json!({"text": cut_line(&name, TOOL_WIDTH), "bold": true}),
    };
    let head = json!({
        "type": "box",
        "direction": "row",
        "gap": 6,
        "children": [
            icons::kind("subagent", clip(&tip, 500), click),
            {"type": "text", "spans": [title_span]},
            status_node(ctx, sub, click),
            {"type": "link", "id": format!("sav:{at}"), "text": ctx.tr(UI_VIEW)},
        ],
    });
    let mut card_children = vec![head];
    if let Some(step) = latest_step(ctx, state, sub).filter(|_| sub.active()) {
        card_children.push(inset(22, muted(cut_line(&step, COMMAND_WIDTH))));
    } else if let Some(description) = sub
        .description
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty() && *d != name)
    {
        card_children.push(inset(22, muted(cut_line(description, COMMAND_WIDTH))));
    }
    json!({
        "type": "box",
        "id": format!("sub{at}"),
        "gap": 0,
        "children": [{
            "type": "box",
            "id": id,
            "style": "surface",
            "click": true,
            "activate": true,
            "gap": 4,
            "children": card_children,
        }],
    })
}

/// The bar above the entries of a subagent: back, its name, its state and Stop.
pub(super) fn subagent_bar(ctx: &Ctx, state: &State, at: usize) -> Value {
    let sub = &state.subagents[at];
    let name = subagent_name(ctx, sub);
    let title = json!({"type": "box", "direction": "row", "gap": 6, "children": [
        bold(cut_line(&name, TOOL_WIDTH)),
        status_node(ctx, sub, None),
    ]});
    let mut children = vec![
        icon_button("subback", ctx.tr(UI_BACK), BACK_ICON, false),
        title,
    ];
    if sub.can_stop() {
        children.push(icon_button("substop", ctx.tr(UI_STOP), "winc:stop", false));
    }
    let mut bar = file_row(children);
    bar["id"] = json!(SUBAGENT_BAR);
    bar
}
