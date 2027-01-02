//! The composer: the input, the dropdowns for the choices of the agent, Send and Stop, and the
//! messages that wait in the queue.

use super::*;

/// The most characters of the description of an option that shows behind its name.
const SHORT_NOTE: usize = 24;

/// The most models that a dropdown lists. More are listed in a picker that filters them.
const MAX_LISTED: usize = 15;
/// The longest label and detail of a picker item.
const MAX_PICK: usize = 200;
/// The most characters of the chosen option in the row below the input.
const MAX_LABEL: usize = 18;
/// The width of an icon button, of the ring for the context, and of a dropdown beside its label.
const BUTTON: f64 = 28.0;
const RING: f64 = 16.0;
const DROPDOWN: f64 = 28.0;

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

/// The dropdown that approves the requests of an agent without modes.
pub const BYPASS: &str = "bypass";
/// Parts of the names that agents give to a mode without permission requests.
const OPEN_MODES: [&str; 3] = ["bypass", "full-access", "yolo"];

/// The index of the entry after the modes of the agent with which the plugin approves the requests
/// of the chat. An agent that has such a mode itself gets no entry, unless it is `on`.
pub fn bypass_entry(choice: &Choice, on: bool) -> Option<usize> {
    let own = choice.values.iter().any(|(value, _)| {
        let value = value.to_ascii_lowercase();
        OPEN_MODES.iter().any(|name| value.contains(name))
    });
    let mode = choice.category.as_deref() == Some("mode");
    (mode && (on || !own)).then(|| choice.values.len().min(MAX_DROPDOWN))
}

/// The dropdowns for the choices the agent offers, in the order of [`SHOWN_CATEGORIES`]. Each is a
/// compact select with its name and value as the tooltip. A choice without values is left out.
/// Labels that do not fit in one line share the room before Send.
fn selects_node(ctx: &Ctx, state: &State) -> Value {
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
                    .map(|(at, choice)| select_node(ctx, at, choice, state.bypass)),
            );
        }
        let mode = |choice: &Choice| {
            choice.category.as_deref() == Some("mode") && !choice.values.is_empty()
        };
        if !state.choices.iter().any(mode) {
            controls.push(json!({
                "type": "select",
                "id": BYPASS,
                "compact": true,
                "opens": "up",
                "tooltip": cut_chars(&ctx.tr(UI_BYPASS_TIP), MAX_TOOLTIP),
                "options": [ctx.tr(UI_ASK), ctx.tr(UI_BYPASS)],
                "value": usize::from(state.bypass),
            }));
        }
    }
    fit_labels(ctx, state, &mut controls);
    json!({"type": "box", "direction": "row", "gap": SELECT_GAP, "children": controls})
}

/// Cuts the labels of the chosen options so that the dropdowns fit beside the other controls.
fn fit_labels(ctx: &Ctx, state: &State, controls: &mut [Value]) {
    let shown = |control: &Value| {
        if control["text"].is_string() {
            return control["text"].as_str().map(str::to_owned);
        }
        let option = &control["options"][control["value"].as_u64()? as usize];
        option
            .as_str()
            .or(option["label"].as_str())
            .map(str::to_owned)
    };
    let labels: Vec<String> = (controls.iter())
        .map(|control| shown(control).unwrap_or_default())
        .collect();
    let speeds = state.choices.iter().filter(|choice| is_speed(choice));
    let buttons = 2 + speeds.count();
    let gap = f64::from(SELECT_GAP);
    let others = BUTTON * buttons as f64 + RING + gap * (buttons + 1) as f64;
    let own = DROPDOWN * controls.len() as f64 + gap * controls.len().saturating_sub(1) as f64;
    let room = (panel_width(ctx) - others - own) / font_scale(&ctx.chats());
    let limit = share(labels.iter().map(|label| text_width(label)).collect(), room);
    for (control, label) in controls.iter_mut().zip(labels) {
        if control["text"].is_string() {
            control["text"] = json!(tab_text("", &label, limit) + " ▾");
            continue;
        }
        let Some(at) = control["value"].as_u64() else {
            continue;
        };
        let option = &mut control["options"][at as usize];
        let cut = json!(tab_text("", &label, limit));
        if option.is_string() {
            *option = cut;
        } else {
            option["label"] = cut;
        }
    }
}

/// Whether the choice is the speed of the model, which a button of its own changes.
fn is_speed(choice: &Choice) -> bool {
    choice.category.as_deref() == Some("speed") && !choice.values.is_empty()
}

/// Splits an option display name into `(clean_label, optional_group)`.
///
/// Strips redundant leading prefixes like `"Thinking: "` across every option of a choice, and
/// extracts the provider of a model like `"claude-opus-4-7 (anyrouter)"` or `"openai/gpt-5"` into
/// native dropdown groups. A name without a provider takes it from [`model_id`].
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

/// The value or the description of a model when it is an identifier like `"openai/gpt-5"`.
fn model_id(choice: &Choice, index: usize) -> Option<&str> {
    let id = |text: &&str| text.contains('/') && !text.contains(char::is_whitespace);
    let model = choice.category.as_deref() == Some("model");
    [&choice.values[index].0, &choice.notes[index]]
        .map(String::as_str)
        .into_iter()
        .find(id)
        .filter(|_| model)
}

/// The label and the group of each option.
fn split_options(choice: &Choice) -> Vec<(String, Option<String>)> {
    (choice.values.iter().enumerate().take(MAX_DROPDOWN))
        .map(|(index, (value, name))| {
            let name = if name.is_empty() { value } else { name };
            let (label, group) = split_option(name, choice.category.as_deref(), &choice.name);
            let provider = || Some(model_id(choice, index)?.rsplit_once('/')?.0.to_owned());
            (label, group.or_else(provider))
        })
        .collect()
}

/// The options of a choice for a picker: each label with its identifier, or its group and note.
pub fn pick_items(choice: &Choice) -> Vec<(String, Option<String>)> {
    (split_options(choice).into_iter().enumerate())
        .map(|(index, (label, group))| {
            let note = Some(choice.notes[index].clone()).filter(|note| !note.is_empty());
            let parts: Vec<String> = match model_id(choice, index) {
                Some(id) => vec![id.to_owned()],
                None => group.into_iter().chain(note).collect(),
            };
            let detail = cut_line(&parts.join(" · "), MAX_PICK);
            (
                cut_line(&label, MAX_PICK),
                (!detail.is_empty()).then_some(detail),
            )
        })
        .collect()
}

fn select_node(ctx: &Ctx, at: usize, choice: &Choice, bypass: bool) -> Value {
    let parsed = split_options(choice);
    let current = choice.index().filter(|index| *index < parsed.len());
    let mut tooltip = match current {
        Some(index) => match &parsed[index] {
            (label, Some(group)) => format!("{}: {} ({group})", choice.name, label),
            (label, None) => format!("{}: {}", choice.name, label),
        },
        None => choice.name.clone(),
    };
    if let Some(note) = current.map(|index| &choice.notes[index])
        && !note.is_empty()
    {
        tooltip = format!("{tooltip}\n{note}");
    }
    if choice.category.as_deref() == Some("model") && parsed.len() > MAX_LISTED {
        let label = current.map_or(choice.name.as_str(), |index| &parsed[index].0);
        let mut node = subtle_button(format!("pick:{at}"), cut_line(label, MAX_LABEL));
        node["tooltip"] = json!(cut_chars(&tooltip, MAX_TOOLTIP));
        return node;
    }
    let entry = bypass_entry(choice, bypass);
    if entry.is_some() && bypass {
        tooltip = ctx.tr(UI_BYPASS_TIP);
    }
    let noted = winc::lists(&ctx.host, "nodeProperties", "select", "options.note");
    let mut options: Vec<Value> = parsed
        .into_iter()
        .enumerate()
        .map(|(index, (label, group))| {
            // A short note, such as the price of a model, helps to choose. A sentence would
            // widen the list.
            let note = Some(&choice.notes[index])
                .filter(|note| !note.is_empty() && note.chars().count() <= SHORT_NOTE)
                .filter(|note| model_id(choice, index) != Some(note));
            let shown = match note {
                _ if current == Some(index) => short_label(&label, choice.category.as_deref()),
                Some(note) if !noted => cut_chars(&format!("{label}  {note}"), MAX_NODE_TEXT),
                _ => cut_chars(&label, MAX_NODE_TEXT),
            };
            let mut option = json!({"label": shown});
            if let Some(group) = group {
                option["group"] = json!(cut_chars(&group, MAX_NODE_TEXT));
            }
            if let Some(note) = note.filter(|_| noted) {
                option["note"] = json!(note);
            }
            option
        })
        .collect();
    if entry.is_some() {
        options.push(json!({"label": ctx.tr(UI_BYPASS)}));
    }
    json!({
        "type": "select",
        "id": format!("cfg:{at}"),
        "compact": true,
        "opens": "up",
        "tooltip": cut_chars(&tooltip, MAX_TOOLTIP),
        "options": options,
        "value": entry.filter(|_| bypass).or(current),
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

/// The suggested message while the input shows it: nothing is typed and the agent is idle.
pub fn suggestion<'a>(ctx: &Ctx, state: &'a State) -> Option<&'a str> {
    let shown = composer_open(state)
        && !state.prompting
        && state.input.is_empty()
        && winc::supports(&ctx.host, winc::REV_KEYS);
    state.suggestion.as_deref().filter(|_| shown)
}

/// Whether the input box is disabled and its placeholder.
fn input_state(ctx: &Ctx, state: &State) -> (bool, String) {
    let agent = agents::find(&state.agents, &state.provider);
    if composer_writable(state) {
        if let Some(suggestion) = suggestion(ctx, state) {
            return (
                false,
                cut_chars(
                    &suggestion.split_whitespace().collect::<Vec<_>>().join(" "),
                    MAX_NODE_TEXT,
                ),
            );
        }
        let waiting = state.waiting().filter(|_| state.prompting);
        let key = if let Some(waiting) = waiting {
            waiting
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

/// Whether the input declares Up and Down for the sent messages.
fn recall_keys(ctx: &Ctx, state: &State) -> bool {
    composer_writable(state)
        && winc::supports(&ctx.host, winc::REV_KEYS)
        && crate::session::recalls(state)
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
    let suggests = suggestion(ctx, state).is_some();
    let recalls = recall_keys(ctx, state);
    format!("{disabled}|{open}|{keys}|{recalls}|{suggests}|{drops}|{placeholder}")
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
    } else {
        let mut keys = Vec::new();
        if recall_keys(ctx, state) {
            keys.extend(["up", "down"]);
        }
        if suggestion(ctx, state).is_some() {
            keys.push("tab");
            node["tooltip"] = json!(ctx.tr(UI_TAKE_SUGGESTION));
        }
        if !keys.is_empty() {
            node["keys"] = json!(keys);
        }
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
        selects_node(ctx, state),
    ];
    if state.phase == Phase::Ready {
        let choices = state.choices.iter().enumerate();
        let speeds = choices.filter(|(_, choice)| is_speed(choice));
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

/// Whether the message can join the running turn. A command needs a turn of its own.
pub fn can_steer(state: &State, queued: &Queued) -> bool {
    state.caps.steering
        && state.phase == Phase::Ready
        && state.prompting
        && state.stop_sent.is_none()
        && state.send_now.is_none()
        && !queued.text.starts_with('/')
}

/// A message waiting in the queue: text/attachments on the left, the buttons on the right.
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
    let unnamed = crate::context::unnamed(&queued.context, &queued.text);
    if !unnamed.is_empty() {
        children.push(muted(unnamed.join(", ")));
    }
    children.extend(queued_images(ctx, state, queued));
    let text = json!({"type": "box", "gap": 4, "children": children});
    let mut row = vec![text];
    if queued.steering {
        return file_row(row);
    }
    if can_steer(state, queued) {
        let id = format!("qg:{}", queued.id);
        row.push(icon_button(&id, ctx.tr(UI_STEER), STEER_ICON, false));
    }
    if state.phase == Phase::Ready {
        let (send, icon) = if state.prompting {
            (UI_STOP_AND_SEND, "winc:stop")
        } else {
            (UI_SEND_NOW, "winc:send")
        };
        let id = format!("qs:{}", queued.id);
        row.push(icon_button(&id, ctx.tr(send), icon, false));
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
    use super::composer_open;
    use crate::state::{Phase, State, Workspace};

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
}
