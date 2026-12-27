//! The code added to a message: a row for each item above the input and the labels on queued
//! messages.

use super::*;
use crate::state::ContextItem;

/// The labels of `items`, such as `main.rs:12-30, lib.rs:4`.
pub(super) fn labels(items: &[ContextItem]) -> String {
    let labels: Vec<String> = items.iter().map(ContextItem::label).collect();
    labels.join(", ")
}

/// Compact inline chips for each attached file or code selection above the input.
pub(super) fn context_nodes(ctx: &Ctx, state: &State) -> Vec<Value> {
    let remove = ctx.tr(UI_REMOVE);
    state
        .context
        .iter()
        .map(|item| {
            let full = item.label();
            let label = short_name(&full, 36);
            json!({
                "type": "button",
                "id": format!("cr:{}", item.id),
                "style": "chip",
                "dismiss": true,
                "icon": "winc:file",
                "text": label,
                "tooltip": cut_chars(&format!("{remove} · {full}"), MAX_TOOLTIP),
            })
        })
        .collect()
}
