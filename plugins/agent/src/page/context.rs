//! The code added to the message being written.

use super::*;

/// The most lines of an item that its tooltip shows.
const PREVIEW_LINES: usize = 8;

/// Compact inline chips for each attached file or code selection above the input.
pub(super) fn context_nodes(ctx: &Ctx, state: &State) -> Vec<Value> {
    let remove = ctx.tr(UI_REMOVE);
    state
        .context
        .iter()
        .map(|item| {
            let mut tip = format!("{remove} · {}\n", item.label);
            for line in item.text.lines().take(PREVIEW_LINES) {
                tip = format!("{tip}\n{line}");
            }
            json!({
                "type": "button",
                "id": format!("cr:{}", item.id),
                "style": "chip",
                "dismiss": true,
                "icon": "winc:file",
                "text": short_name(&item.label, 36),
                "tooltip": cut_chars(&tip, MAX_TOOLTIP),
            })
        })
        .collect()
}
