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

fn select_node(at: usize, choice: &Choice) -> Value {
    let mut names: Vec<&str> = choice
        .values
        .iter()
        .take(MAX_DROPDOWN)
        .map(|(value, name)| if name.is_empty() { value } else { name }.as_str())
        .collect();
    let current = choice.index().filter(|index| *index < names.len());
    let tooltip = match current {
        Some(index) => format!("{}: {}", choice.name, names[index]),
        None => choice.name.clone(),
    };
    // The chosen value stands without its remark in brackets, so that the controls fit on a line.
    if let Some(index) = current
        && let Some((name, _)) = names[index].split_once(" (")
    {
        names[index] = name;
    }
    json!({
        "type": "select",
        "id": format!("cfg:{at}"),
        "compact": true,
        "opens": "up",
        "tooltip": tooltip.chars().take(500).collect::<String>(),
        "options": names,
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
        } else if matches!(state.phase, Phase::Working(_)) {
            UI_PLACEHOLDER_CONNECTING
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

/// Whether the input receives pasted and dropped images: the agent accepts them and Winc can
/// deliver them.
fn takes_images(ctx: &Ctx, state: &State) -> bool {
    state.phase == Phase::Ready && state.caps.image && winc::supports(&ctx.host, winc::REV_IMAGES)
}

pub(super) fn input_look(ctx: &Ctx, state: &State) -> String {
    let (disabled, placeholder) = input_state(ctx, state);
    let keys = slash::keys_active(ctx, state);
    let images = takes_images(ctx, state);
    format!("{disabled}|{keys}|{images}|{placeholder}")
}

pub(super) fn input_node(ctx: &Ctx, state: &State) -> Value {
    let (disabled, placeholder) = input_state(ctx, state);
    let multiline = !disabled || !state.input.is_empty();
    let mut node = json!({
        "type": "input",
        "id": INPUT,
        "multiline": multiline,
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
    if !disabled && takes_images(ctx, state) {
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
    let mut children = Vec::new();
    if state.phase == Phase::Ready && state.caps.image {
        let full = state.attachments.len() >= crate::attach::MAX_ATTACHED;
        children.push(disabled(
            icon_button("attach", ctx.tr(UI_ATTACH), "icons/attach.svg", false),
            full,
        ));
    }
    children.push(selects_node(state));
    children.push(if state.prompting {
        icon_button("stop", ctx.tr(UI_STOP), "winc:stop", false)
    } else {
        icon_button("send", ctx.tr(UI_SEND), "winc:send", true)
    });
    json!({"type": "box", "id": ACTIONS, "gap": 0, "children": [
        icons::spacer(1, 8),
        {"type": "box", "direction": "row", "gap": 0, "children": children},
    ]})
}

pub(super) fn composer_node(ctx: &Ctx, state: &State) -> Value {
    json!({
        "type": "box",
        "id": COMPOSER,
        "style": "card",
        "gap": 0,
        "children": [
            attachments_node(ctx, state),
            input_node(ctx, state),
            actions_node(ctx, state),
        ],
    })
}

/// A message that is not sent yet, with a line that says when it is sent and links to send it at
/// once or to remove it.
pub(super) fn queued_node(ctx: &Ctx, state: &State, queued: &Queued) -> Value {
    let note = match state.phase {
        _ if state.paused => UI_QUEUED_PAUSED,
        Phase::Ready if state.prompting => UI_QUEUED,
        Phase::Working(_) => UI_QUEUED_CONNECTING,
        _ => UI_QUEUED_PAUSED,
    };
    let mut links = Vec::new();
    if state.phase == Phase::Ready {
        let send = if state.prompting {
            UI_STOP_AND_SEND
        } else {
            UI_SEND_NOW
        };
        links.push(json!({
            "type": "link",
            "id": format!("qs:{}", queued.id),
            "text": ctx.tr(send),
        }));
    }
    links.push(json!({
        "type": "link",
        "id": format!("qr:{}", queued.id),
        "text": ctx.tr(UI_REMOVE),
    }));
    let mut children = Vec::new();
    if !queued.text.is_empty() {
        children.push(json!({"type": "text", "text": clip(&queued.text, MAX_TEXT)}));
    }
    if !queued.context.is_empty() {
        children.push(muted(labels(&queued.context)));
    }
    children.extend(queued_images(ctx, state, queued));
    children.push(muted(ctx.tr(note)));
    children.push(json!({"type": "box", "direction": "row", "gap": 12, "children": links}));
    json!({"type": "box", "style": "card", "gap": 4, "children": children})
}
