//! The composer: the input, the dropdowns for the choices of the agent, Send and Stop, and the
//! messages that wait in the queue.

use super::*;

/// The most characters of the description of an option that shows behind its name.
const SHORT_NOTE: usize = 24;
/// The most characters of the chosen option in the row below the input.
const MAX_LABEL: usize = 18;

/// The button of the speed of the model. A click chooses the next speed, and the first one after
/// the last. The icon is an outline for the first speed, filled for the second and doubled above.
fn speed_node(at: usize, choice: &Choice) -> Value {
    let current = (choice.values.iter())
        .position(|(value, _)| *value == choice.current)
        .unwrap_or(0);
    let next = (current + 1) % choice.values.len();
    let icon = SPEED_ICONS[current.min(SPEED_ICONS.len() - 1)];
    let mut tooltip = format!("{}: {}", choice.name, choice.values[current].1);
    // The agent says in the text of the choice why a faster speed is not available.
    let note = [&choice.notes[current], &choice.about];
    if let Some(note) = note.into_iter().find(|note| !note.is_empty()) {
        tooltip = format!("{tooltip}\n{note}");
    }
    icon_button(&format!("speed:{at}:{next}"), tooltip, icon, false)
}

/// Whether `choice` is a mode selector that already exposes a native bypass option.
fn has_native_bypass(choice: &Choice) -> bool {
    choice.values.iter().any(|(value, name)| {
        value.to_ascii_lowercase().contains("bypass")
            || name.to_ascii_lowercase().contains("bypass")
    })
}

/// The option index of the virtual client-side `Bypass` entry appended to a mode selector, or
/// `None` when `choice` is not a mode selector or already provides a native bypass mode.
pub fn bypass_option_index(choice: &Choice) -> Option<usize> {
    if choice.category.as_deref() != Some("mode")
        || choice.values.is_empty()
        || has_native_bypass(choice)
    {
        return None;
    }
    Some(choice.values.len().min(MAX_DROPDOWN))
}

/// Fallback mode dropdown shown only when an agent offers no `mode` selector of its own.
fn fallback_bypass_node(bypass_on: bool) -> Value {
    let options = if bypass_on {
        vec![json!("Default"), json!("Bypass")]
    } else {
        vec![json!("Default"), json!("Bypass  Auto-approve all")]
    };
    let tooltip = if bypass_on {
        "Mode: Bypass\nAuto-approving all tool permission requests"
    } else {
        "Mode: Default"
    };
    json!({
        "type": "select",
        "id": "bypass_mode",
        "compact": true,
        "opens": "up",
        "tooltip": tooltip,
        "options": options,
        "value": if bypass_on { 1 } else { 0 },
    })
}

/// The dropdowns for the choices the agent offers: model, thinking level,
/// then mode. Each is a compact select with its name and value as the tooltip. A choice without
/// values is left out. They wrap inside their own box, so Send stays at the right end.
fn selects_node(state: &State) -> Value {
    let mut controls: Vec<Value> = Vec::new();
    if state.phase == Phase::Ready {
        let bypass_on = state.memory.bypass_permissions;
        let mut has_mode = false;
        for category in SHOWN_CATEGORIES {
            for (at, choice) in state.choices.iter().enumerate() {
                if choice.category.as_deref() == Some(category) && !choice.values.is_empty() {
                    if category == "mode" {
                        has_mode = true;
                    }
                    controls.push(select_node(at, choice, bypass_on));
                }
            }
        }
        if !has_mode {
            controls.push(fallback_bypass_node(bypass_on));
        }
    }
    json!({"type": "box", "direction": "row", "gap": SELECT_GAP, "children": controls})
}

/// Splits an option display name into `(clean_label, optional_group)`.
///
/// Strips redundant leading prefixes like `"Thinking: "` across every option of a choice, and
/// extracts the provider of a model like `"claude-opus-4-7 (anyrouter)"` or `"openai/gpt-5"` into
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
    let suffix = (text
        .strip_suffix(')')
        .and_then(|body| body.rsplit_once(" (")))
    .or_else(|| text.strip_suffix('）')?.rsplit_once('（'));
    if let Some((head, group)) = suffix {
        let (head, group) = (head.trim(), group.trim());
        if !head.is_empty() && !group.is_empty() {
            return (head.to_owned(), Some(group.to_owned()));
        }
    }
    if category == Some("model")
        && let Some((group, head)) = text.rsplit_once('/')
        && !head.is_empty()
        && !group.is_empty()
        && !group.ends_with(' ')
    {
        return (head.to_owned(), Some(group.to_owned()));
    }
    (text.to_owned(), None)
}

/// The label of the chosen option in the row below the input. The tooltip has it in full.
fn short_label(label: &str, category: Option<&str>) -> String {
    let words = ["permissions", "mode"];
    let short = (label.rsplit_once(' '))
        .filter(|(_, last)| {
            category == Some("mode") && words.iter().any(|word| last.eq_ignore_ascii_case(word))
        })
        .map_or(label, |(head, _)| head);
    cut_line(short, MAX_LABEL)
}

fn select_node(at: usize, choice: &Choice, bypass_on: bool) -> Value {
    let raw_names: Vec<String> = choice
        .values
        .iter()
        .take(MAX_DROPDOWN)
        .map(|(value, name)| if name.is_empty() { value } else { name }.clone())
        .collect();
    let virtual_bypass = bypass_option_index(choice);
    let bypass_active = bypass_on && virtual_bypass.is_some();
    let current = if bypass_active {
        virtual_bypass
    } else {
        choice.index().filter(|index| *index < raw_names.len())
    };
    let parsed: Vec<(String, Option<String>)> = raw_names
        .iter()
        .map(|name| split_option(name, choice.category.as_deref(), &choice.name))
        .collect();
    let mut tooltip = if bypass_active {
        format!(
            "{}: Bypass\nAuto-approving all tool permission requests",
            choice.name
        )
    } else {
        match current {
            Some(index) => match &parsed[index] {
                (label, Some(group)) => format!("{}: {} ({group})", choice.name, label),
                (label, None) => format!("{}: {}", choice.name, label),
            },
            None => choice.name.clone(),
        }
    };
    if !bypass_active
        && let Some(note) = current.map(|index| &choice.notes[index])
        && !note.is_empty()
    {
        tooltip = format!("{tooltip}\n{note}");
    }
    let grouped = parsed.iter().any(|(_, group)| group.is_some());
    let mut options: Vec<Value> = parsed
        .into_iter()
        .enumerate()
        .map(|(index, (label, group))| {
            let shown = if current == Some(index) {
                short_label(&label, choice.category.as_deref())
            } else {
                // A short note, such as the price of a model, helps to choose. A sentence would
                // widen the list.
                let note = &choice.notes[index];
                let short = !note.is_empty() && note.chars().count() <= SHORT_NOTE;
                let note = if short {
                    format!("  {note}")
                } else {
                    String::new()
                };
                cut_chars(&format!("{label}{note}"), MAX_NODE_TEXT)
            };
            if grouped {
                match group {
                    Some(group) => {
                        json!({"label": shown, "group": cut_chars(&group, MAX_NODE_TEXT)})
                    }
                    None => json!({"label": shown}),
                }
            } else {
                json!(shown)
            }
        })
        .collect();
    if virtual_bypass.is_some() {
        let bypass_label = if bypass_active {
            "Bypass"
        } else {
            "Bypass  Auto-approve all"
        };
        if grouped {
            options.push(json!({"label": bypass_label}));
        } else {
            options.push(json!(bypass_label));
        }
    }
    json!({
        "type": "select",
        "id": format!("cfg:{at}"),
        "compact": true,
        "opens": "up",
        "tooltip": cut_chars(&tooltip, MAX_TOOLTIP),
        "options": options,
        "value": current,
    })
}

/// Whether the input takes text: in an open workspace once the agent has been asked to start.
pub fn composer_writable(state: &State) -> bool {
    state.workspace.is_some()
        && !matches!(state.phase, Phase::Idle | Phase::NeedsInstall)
        && !custom_setup_shown(state)
}

/// Whether the composer sends messages: only once a session is ready in an open workspace.
pub fn composer_open(state: &State) -> bool {
    state.workspace.is_some() && state.phase == Phase::Ready && !custom_setup_shown(state)
}

/// Whether the input box is disabled and its placeholder.
fn input_state(ctx: &Ctx, state: &State) -> (bool, String) {
    let agent = agents::find(&state.agents, &state.provider);
    if composer_writable(state) {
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
    } else if custom_setup_shown(state) {
        (true, ctx.tr(ERROR_CUSTOM))
    } else {
        let text = match &state.phase {
            Phase::NeedsInstall => ctx.format(UI_PLACEHOLDER_INSTALL, &[("agent", &agent.name)]),
            _ => ctx.tr(STATUS_IDLE),
        };
        (true, text)
    }
}

/// Whether the input receives pasted images and dropped files.
fn takes_drops(ctx: &Ctx, state: &State) -> bool {
    composer_writable(state) && winc::supports(&ctx.host, winc::REV_IMAGES)
}

pub(super) fn input_look(ctx: &Ctx, state: &State) -> String {
    let (disabled, placeholder) = input_state(ctx, state);
    let keys = slash::keys_active(ctx, state);
    let drops = takes_drops(ctx, state);
    let open = composer_open(state);
    format!("{disabled}|{open}|{keys}|{drops}|{placeholder}")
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

/// A count of tokens in thousands or millions, such as `84K` or `1.2M`.
fn tokens(count: u64) -> String {
    match count {
        0..1_000 => count.to_string(),
        1_000..1_000_000 => format!("{}K", count / 1_000),
        _ if count.is_multiple_of(1_000_000) => format!("{}M", count / 1_000_000),
        _ => format!("{:.1}M", count as f64 / 1_000_000.0),
    }
}

/// The row under the input. The boxes around the input bring their own distance to it, so a box
/// without content takes no room.
pub(super) fn actions_node(ctx: &Ctx, state: &State) -> Value {
    if !composer_writable(state) {
        return json!({"type": "box", "id": ACTIONS, "children": []});
    }
    let mut children = vec![
        icon_button("attach", ctx.tr(UI_ATTACH), ATTACH_ICON, false),
        selects_node(state),
    ];
    if state.phase == Phase::Ready {
        let choices = state.choices.iter().enumerate();
        let speeds = choices.filter(|(_, choice)| {
            choice.category.as_deref() == Some("speed") && !choice.values.is_empty()
        });
        children.extend(speeds.map(|(at, choice)| speed_node(at, choice)));
    }
    let (percent, tip) = match state.usage {
        Some((used, size)) => {
            let percent = (used * 100 / size).min(100);
            let values = [
                ("percent", &*percent.to_string()),
                ("used", &*tokens(used)),
                ("size", &*tokens(size)),
            ];
            (percent, ctx.format(UI_CONTEXT, &values))
        }
        None => (0, ctx.tr(UI_CONTEXT_UNKNOWN)),
    };
    children.push(icons::share(percent, &tip));
    children.push(if state.busy() {
        let label = ctx.tr(UI_STOP);
        json!({
            "type": "button",
            "id": "stop",
            "text": cut_chars(&label, MAX_NODE_TEXT),
            "icon": "winc:stop",
            "compact": true,
            "tooltip": cut_chars(&label, MAX_TOOLTIP),
        })
    } else {
        let send = icon_button("send", ctx.tr(UI_SEND), "winc:send", true);
        disabled(send, !composer_open(state))
    });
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
    if composer_writable(state) {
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
    use super::{bypass_option_index, composer_open, select_node, selects_node};
    use crate::acp::Choice;
    use crate::state::{Phase, State, Workspace};

    fn mode_choice(values: &[(&str, &str)], current: &str) -> Choice {
        Choice {
            id: "mode".into(),
            name: "Mode".into(),
            category: Some("mode".into()),
            about: String::new(),
            current: current.into(),
            values: values
                .iter()
                .map(|(v, n)| ((*v).into(), (*n).into()))
                .collect(),
            notes: vec![String::new(); values.len()],
            legacy_mode: false,
        }
    }

    #[test]
    fn composer_opens_only_when_session_is_ready() {
        let mut state = State::new();
        state.workspace = Some(Workspace::local("/tmp/project"));
        for phase in [
            Phase::Idle,
            Phase::NeedsInstall,
            Phase::Working("Connecting…".to_owned()),
            Phase::NeedAuth,
            Phase::Failed("error".to_owned()),
        ] {
            state.phase = phase;
            assert!(!composer_open(&state));
        }
        state.phase = Phase::Ready;
        assert!(composer_open(&state));
    }

    #[test]
    fn appends_bypass_to_mode_dropdown_without_duplicating_native() {
        let agy = mode_choice(
            &[("default", "Default"), ("auto", "Auto"), ("plan", "Plan")],
            "default",
        );
        assert_eq!(bypass_option_index(&agy), Some(3));

        let off = select_node(0, &agy, false);
        assert_eq!(off["value"], 0);
        assert_eq!(off["options"].as_array().unwrap().len(), 4);
        assert_eq!(off["options"][3], "Bypass  Auto-approve all");

        let on = select_node(0, &agy, true);
        assert_eq!(on["value"], 3);
        assert_eq!(on["options"][3], "Bypass");

        let native = mode_choice(
            &[
                ("default", "Default"),
                ("bypassPermissions", "Bypass permissions"),
            ],
            "default",
        );
        assert_eq!(bypass_option_index(&native), None);
    }

    #[test]
    fn adds_fallback_bypass_select_when_agent_has_no_mode_choice() {
        let mut state = State::new();
        state.phase = Phase::Ready;
        state.memory.bypass_permissions = true;
        let node = selects_node(&state);
        let children = node["children"].as_array().unwrap();
        assert_eq!(children.len(), 1);
        assert_eq!(children[0]["id"], "bypass_mode");
        assert_eq!(children[0]["value"], 1);
    }
}
