//! The composer: the input, the dropdowns for the choices of the agent, Send and Stop, and the
//! messages that wait in the queue.

use super::*;

/// The dropdowns for the choices the agent offers: model, thinking level,
/// then mode. Each is a compact select with its name and value as the tooltip. A choice without
/// values is left out. They wrap inside their own box, so Send stays at the right end.
fn selects_node(state: &State) -> Value {
    let mut controls: Vec<Value> = Vec::new();
    if state.phase == Phase::Ready {
        for category in SHOWN_CATEGORIES {
            controls.extend(
                state
                    .choices
                    .iter()
                    .enumerate()
                    .filter(|(_, choice)| {
                        choice.category.as_deref() == Some(category) && !choice.values.is_empty()
                    })
                    .map(|(at, choice)| select_node(at, choice)),
            );
        }
    }
    json!({"type": "box", "direction": "row", "gap": SELECT_GAP, "children": controls})
}

/// Splits an option display name into `(clean_label, optional_group)`.
///
/// Strips redundant leading prefixes like `"Thinking: "` across every option of a choice, and
/// extracts trailing parenthetical provider suffixes like `"claude-opus-4-7 (anyrouter)"` into
/// native dropdown groups.
fn split_option(raw: &str, category: Option<&str>, choice_name: &str) -> (String, Option<String>) {
    let mut text = raw.trim();
    if let Some((prefix, rest)) = text.split_once(": ") {
        let p = prefix.trim();
        let redundant = category == Some("thought_level")
            || p.eq_ignore_ascii_case("thinking")
            || p.eq_ignore_ascii_case("thought level")
            || p.eq_ignore_ascii_case(choice_name);
        if redundant && !rest.trim().is_empty() {
            text = rest.trim();
        }
    }
    if let Some(body) = text.strip_suffix(')')
        && let Some((head, group)) = body.rsplit_once(" (")
    {
        let (head, group) = (head.trim(), group.trim());
        if !head.is_empty() && !group.is_empty() {
            return (head.to_owned(), Some(group.to_owned()));
        }
    }
    (text.to_owned(), None)
}

fn select_node(at: usize, choice: &Choice) -> Value {
    let raw_names: Vec<String> = choice
        .values
        .iter()
        .take(MAX_DROPDOWN)
        .map(|(value, name)| if name.is_empty() { value } else { name }.clone())
        .collect();
    let current = choice.index().filter(|index| *index < raw_names.len());
    let parsed: Vec<(String, Option<String>)> = raw_names
        .iter()
        .map(|name| split_option(name, choice.category.as_deref(), &choice.name))
        .collect();
    let tooltip = match current {
        Some(index) => match &parsed[index] {
            (label, Some(group)) => format!("{}: {} ({group})", choice.name, label),
            (label, None) => format!("{}: {}", choice.name, label),
        },
        None => choice.name.clone(),
    };
    let grouped = parsed.iter().any(|(_, group)| group.is_some());
    let options: Vec<Value> = parsed
        .into_iter()
        .enumerate()
        .map(|(index, (label, group))| {
            let shown = if current == Some(index) {
                cut_line(&label, 24)
            } else {
                label
            };
            if grouped {
                match group {
                    Some(group) => json!({"label": shown, "group": group}),
                    None => json!({"label": shown}),
                }
            } else {
                json!(shown)
            }
        })
        .collect();
    json!({
        "type": "select",
        "id": format!("cfg:{at}"),
        "compact": true,
        "opens": "up",
        "tooltip": tooltip.chars().take(500).collect::<String>(),
        "options": options,
        "value": current,
    })
}

/// Whether the composer takes text: the agent is ready or starting, or it is not running and the
/// next message starts it.
pub fn composer_open(state: &State) -> bool {
    // Without a folder the agent cannot start, so a message would wait for nothing.
    if state.workspace.is_none() {
        return false;
    }
    match state.phase {
        Phase::Ready => true,
        Phase::Idle | Phase::Failed(_) | Phase::Working(_) => !custom_setup_shown(state),
        Phase::NeedAuth => false,
    }
}

/// Whether the input box is disabled and its placeholder.
fn input_state(ctx: &Ctx, state: &State) -> (bool, String) {
    let agent = agents::find(&state.agents, &state.provider);
    if composer_open(state) {
        let key = if state.prompting && state.waiting_approval() {
            STATUS_APPROVAL
        } else if state.prompting {
            UI_PLACEHOLDER_QUEUE
        } else if state.commands.is_empty() {
            UI_PLACEHOLDER
        } else {
            UI_PLACEHOLDER_COMMANDS
        };
        (false, ctx.format(key, &[("agent", &agent.name)]))
    } else if state.workspace.is_none() {
        (true, ctx.tr(ERROR_NO_WORKSPACE))
    } else if state.phase == Phase::NeedAuth {
        (true, ctx.tr(STATUS_AUTH))
    } else {
        (true, ctx.tr(ERROR_CUSTOM))
    }
}

/// Whether the input receives pasted images and dropped files.
fn takes_drops(ctx: &Ctx, state: &State) -> bool {
    composer_open(state) && winc::supports(&ctx.host, winc::REV_IMAGES)
}

pub(super) fn input_look(ctx: &Ctx, state: &State) -> String {
    let (disabled, placeholder) = input_state(ctx, state);
    let keys = slash::keys_active(ctx, state);
    let drops = takes_drops(ctx, state);
    format!("{disabled}|{keys}|{drops}|{placeholder}")
}

pub(super) fn input_node(ctx: &Ctx, state: &State) -> Value {
    let (disabled, placeholder) = input_state(ctx, state);
    let multiline = !disabled || !state.input.is_empty();
    let mut node = json!({
        "type": "input",
        "id": INPUT,
        "multiline": multiline,
        "minLines": 1,
        "placeholder": placeholder,
        "value": state.input,
        "disabled": disabled,
    });
    if multiline {
        node["submit"] = json!("enter");
    }
    if !disabled && slash::keys_active(ctx, state) {
        node["keys"] = json!(slash::KEYS);
    }
    if !disabled && takes_drops(ctx, state) {
        node["images"] = json!(true);
    }
    node
}

/// The row under the input. The boxes around the input bring their own distance to it, so a box
/// without content takes no room.
pub(super) fn actions_node(ctx: &Ctx, state: &State) -> Value {
    if !composer_open(state) {
        return json!({"type": "box", "id": ACTIONS, "children": []});
    }
    let children = vec![
        icon_button("attach", ctx.tr(UI_ATTACH), ATTACH_ICON, false),
        selects_node(state),
        if state.busy() {
            let label = ctx.tr(UI_STOP);
            json!({
                "type": "button",
                "id": "stop",
                "text": label,
                "icon": "winc:stop",
                "compact": true,
                "tooltip": label,
            })
        } else {
            icon_button("send", ctx.tr(UI_SEND), "winc:send", true)
        },
    ];
    json!({
        "type": "box",
        "id": ACTIONS,
        "direction": "row",
        "gap": SELECT_GAP,
        "children": children,
    })
}

pub(super) fn composer_node(ctx: &Ctx, state: &State) -> Value {
    let mut node = json!({
        "type": "box",
        "id": COMPOSER,
        "gap": 4,
        "children": [
            attachments_node(ctx, state),
            input_node(ctx, state),
            actions_node(ctx, state),
        ],
    });
    if composer_open(state) {
        node["style"] = json!("card");
        node["drop"] = json!(true);
    }
    node
}

/// A message waiting in the queue: text/attachments on the left, Send-now and Remove on the right.
fn queued_node(ctx: &Ctx, state: &State, queued: &Queued) -> Value {
    let paused = match state.phase {
        _ if queued.id <= state.paused => true,
        Phase::Ready if state.prompting => false,
        Phase::Working(_) => false,
        _ => true,
    };
    let mut children = Vec::new();
    if !queued.text.is_empty() {
        let mut spans = vec![json!({"text": clip(&queued.text, MAX_TEXT)})];
        if paused {
            spans.push(json!({"text": format!("  {}", ctx.tr(UI_QUEUED_PAUSED)), "dim": true}));
        }
        children.push(json!({"type": "text", "spans": spans}));
    } else if paused {
        children.push(muted(ctx.tr(UI_QUEUED_PAUSED)));
    }
    if !queued.context.is_empty() {
        children.push(muted(labels(&queued.context)));
    }
    children.extend(queued_images(ctx, state, queued));
    let text = json!({"type": "box", "gap": 4, "children": children});
    let mut row = vec![text];
    if state.phase == Phase::Ready {
        let send = if state.prompting {
            UI_STOP_AND_SEND
        } else {
            UI_SEND_NOW
        };
        let id = format!("qs:{}", queued.id);
        row.push(icon_button(&id, ctx.tr(send), "winc:send", false));
    }
    let id = format!("qr:{}", queued.id);
    row.push(icon_button(&id, ctx.tr(UI_REMOVE), CLOSE_ICON, false));
    file_row(row)
}

/// A compact card docked above the composer holding all queued follow-up messages.
pub(super) fn queue_card(ctx: &Ctx, state: &State) -> Option<Value> {
    if state.queue.is_empty() {
        return None;
    }
    let count = state.queue.len();
    let header = json!({
        "type": "text",
        "spans": [
            {"text": ctx.tr(UI_QUEUED_HEADER), "bold": true},
            {"text": format!(" · {count}  "), "dim": true},
            {"text": ctx.tr(UI_QUEUED_HINT), "dim": true},
        ],
    });
    let mut children = vec![header];
    children.extend(
        state
            .queue
            .iter()
            .map(|queued| queued_node(ctx, state, queued)),
    );
    Some(json!({
        "type": "box",
        "style": "card",
        "gap": 6,
        "children": children,
    }))
}

#[cfg(test)]
mod tests {
    use super::{select_node, split_option};
    use crate::acp::Choice;

    #[test]
    fn split_option_strips_thinking_prefix_and_extracts_provider_group() {
        assert_eq!(
            split_option("Thinking: xhigh", Some("thought_level"), "Thinking"),
            ("xhigh".to_owned(), None)
        );
        assert_eq!(
            split_option("Thinking: minimal", Some("thought_level"), "Thinking"),
            ("minimal".to_owned(), None)
        );
        assert_eq!(
            split_option("claude-opus-4-7 (anyrouter)", Some("model"), "Model"),
            ("claude-opus-4-7".to_owned(), Some("anyrouter".to_owned()))
        );
        assert_eq!(
            split_option("gemini-4-neon-cc-format", Some("model"), "Model"),
            ("gemini-4-neon-cc-format".to_owned(), None)
        );
    }

    #[test]
    fn select_node_tooltip_deduplicates_thinking_prefix_and_keeps_provider_group() {
        let thinking = Choice {
            id: "thought".to_owned(),
            name: "Thinking".to_owned(),
            category: Some("thought_level".to_owned()),
            current: "xhigh".to_owned(),
            values: vec![("xhigh".to_owned(), "Thinking: xhigh".to_owned())],
            legacy_mode: false,
        };
        let node = select_node(0, &thinking);
        assert_eq!(node["tooltip"], "Thinking: xhigh");
        assert_eq!(node["options"][0], "xhigh");

        let model = Choice {
            id: "model".to_owned(),
            name: "Model".to_owned(),
            category: Some("model".to_owned()),
            current: "opus".to_owned(),
            values: vec![("opus".to_owned(), "claude-opus-4-7 (anyrouter)".to_owned())],
            legacy_mode: false,
        };
        let node = select_node(1, &model);
        assert_eq!(node["tooltip"], "Model: claude-opus-4-7 (anyrouter)");
        assert_eq!(node["options"][0]["label"], "claude-opus-4-7");
        assert_eq!(node["options"][0]["group"], "anyrouter");
    }
}
