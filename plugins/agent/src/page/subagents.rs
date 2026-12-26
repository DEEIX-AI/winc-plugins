//! The row of a subagent in the chat and the view of what it does.

use super::tools::{DETAIL_INDENT, status_name, tool_row};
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

/// The row of a subagent, which opens its view. While it works, its latest step is below.
pub(super) fn subagent_row(ctx: &Ctx, state: &State, at: usize) -> Value {
    let sub = &state.subagents[at];
    let name = subagent_name(ctx, sub);
    let click = format!("sa:{at}");
    let click = Some(click.as_str());
    let mut tip = name.clone();
    if let Some(description) = &sub.description
        && *description != name
    {
        tip = format!("{name}\n{description}");
    }
    let colour = (sub.status == "failed").then_some("ansi:red");
    let mut children = vec![tool_row(
        click,
        vec![
            icons::kind("subagent", clip(&tip, 500), click),
            json!({"type": "text", "spans": [span(cut_line(&name, TOOL_WIDTH), colour)]}),
            status_node(ctx, sub, click),
        ],
    )];
    if let Some(step) = latest_step(ctx, state, sub).filter(|_| sub.active()) {
        children.push(inset(DETAIL_INDENT, muted(cut_line(&step, COMMAND_WIDTH))));
        children.push(icons::spacer(1, 2));
    }
    json!({"type": "box", "id": format!("sub{at}"), "gap": 0, "children": children})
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
        lowered(title),
    ];
    children.push(if sub.can_stop() {
        icon_button("substop", ctx.tr(UI_STOP), "winc:stop", false)
    } else {
        icons::spacer(2, 1)
    });
    let mut bar = file_row(children);
    bar["id"] = json!(SUBAGENT_BAR);
    bar
}
