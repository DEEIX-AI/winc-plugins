//! The top bar and the view that stands in for the chat while the agent is not ready.

use super::*;

pub(super) fn head_node(ctx: &Ctx, state: &State) -> Value {
    let agent = agents::find(&state.agents, &state.provider);
    let (colour, status) = match &state.phase {
        Phase::Idle => ("#90959e", ctx.tr(STATUS_IDLE)),
        Phase::Failed(message) if state.workspace.is_none() => ("#90959e", message.clone()),
        Phase::Failed(message) => ("#e05b60", message.clone()),
        Phase::Working(step) => ("#d59a32", step.clone()),
        Phase::NeedAuth => ("#d59a32", ctx.tr(STATUS_AUTH)),
        Phase::Ready if state.waiting_approval() => ("#d59a32", ctx.tr(STATUS_APPROVAL)),
        Phase::Ready if state.working() => ("#d59a32", ctx.tr(STATUS_WORKING)),
        Phase::Ready => ("#56b87a", ctx.tr(STATUS_READY)),
    };
    let mut tip = format!("{} · {}", ctx.tr(UI_AGENT), agent.name);
    if let Some(title) = chat_title(state) {
        tip.push('\n');
        tip.push_str(title);
    }
    let ready = state.phase == Phase::Ready;
    let history_tip = if state.history_open {
        UI_BACK_TO_CHAT
    } else {
        UI_HISTORY
    };
    let history_on = state.history_open || ready;
    let (titles, active) = tab_titles(ctx);
    let children = vec![
        json!({"type": "box", "direction": "row", "gap": 6, "children": [
            {
                "type": "button",
                "id": "agentbtn",
                "icon": agent.icon,
                "text": format!("{} ▾", agent.name),
                "tooltip": tip.chars().take(500).collect::<String>(),
            },
            icons::dot(colour, &status),
        ]}),
        disabled(
            icon_button("new", ctx.tr(UI_NEW), "winc:add", false),
            chat_empty(state),
        ),
        disabled(
            icon_button(
                "history",
                ctx.tr(history_tip),
                "winc:history",
                state.history_open,
            ),
            !history_on,
        ),
    ];
    let mut rows = vec![json!({"type": "box", "direction": "row", "gap": 4, "children": children})];
    if titles.len() > 1 {
        let empty = vec![json!({"type": "box", "gap": 0, "children": []}); titles.len()];
        rows.push(
            json!({"type": "box", "direction": "row", "gap": 4, "children": [
                {"type": "box", "gap": 0, "children": [{
                    "type": "tabs",
                    "id": TABS,
                    "titles": titles,
                    "selected": active,
                    "children": empty,
                }]},
                icon_button("closechat", ctx.tr(UI_CLOSE_CHAT), CLOSE_ICON, false),
            ]}),
        );
    }
    json!({"type": "box", "id": HEAD, "gap": 4, "children": rows})
}

/// The titles of the chats and the index of the one that is shown. A full dot marks another chat
/// that waits for the user, an empty one another chat that works.
fn tab_titles(ctx: &Ctx) -> (Vec<String>, usize) {
    let chats = ctx.chats();
    let (labels, active) = chats.labels();
    let width = if labels.len() > 2 {
        SHORT_TAB_WIDTH
    } else {
        TAB_WIDTH
    };
    let titles = labels.iter().enumerate().map(|(at, label)| {
        let mark = match (at == active, label.look, label.working) {
            (true, ..) | (_, false, false) => "",
            (_, true, _) => "● ",
            _ => "○ ",
        };
        let title = label
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty());
        let title = title.map_or_else(|| ctx.tr(UI_NEW), |title| cut_columns(title, width));
        format!("{mark}{title}")
    });
    (titles.collect(), active)
}

/// The sign in methods: a button for each with its description below. The button of a method that
/// runs in a terminal has the command as its tooltip.
fn auth_nodes(ctx: &Ctx, state: &State, agent: &AgentInfo) -> Vec<Value> {
    let mut children = Vec::new();
    for (at, method) in state.auth.iter().enumerate() {
        let mut lines = Vec::new();
        if !method.description.is_empty() {
            lines.push(muted(method.description.clone()));
        }
        let open = match &method.kind {
            AuthKind::Agent => button(format!("auth:{at}"), method.name.clone(), false),
            AuthKind::Terminal { args, .. } => {
                let mut open = button(format!("authrun:{at}"), method.name.clone(), false);
                open["icon"] = json!("winc:terminal");
                if let Some(launch) = &state.launch {
                    let command = command_line(launch, args);
                    open["tooltip"] = json!(clip(&command, 500));
                }
                open
            }
        };
        lines.insert(0, open);
        children.push(json!({"type": "box", "gap": 4, "children": lines}));
    }
    if agent.family.is_some() {
        children.push(muted(ctx.tr(AUTH_KEY_FILE)));
    }
    children
}

/// Whether the custom agent asks for its command in a setup view.
pub(super) fn custom_setup_shown(state: &State) -> bool {
    state.provider == agents::CUSTOM
        && (state.editing_custom || state.memory.custom_command.trim().is_empty())
}

/// The button that saves the command of the custom agent. It needs a command.
pub(super) fn save_node(ctx: &Ctx, state: &State) -> Value {
    disabled(
        button(SAVE.to_owned(), ctx.tr(UI_CUSTOM_SAVE), true),
        state.custom_draft.0.trim().is_empty(),
    )
}

/// The inputs for the command and arguments of the custom agent and the buttons that save them.
fn custom_setup_nodes(ctx: &Ctx, state: &State) -> Vec<Value> {
    let mut nodes = vec![bold(ctx.tr(UI_CUSTOM_SETUP))];
    if state.connection.is_some() {
        nodes.push(muted(ctx.tr(UI_CUSTOM_RECONNECT_NOTE)));
    }
    nodes.extend([
        muted(ctx.tr(UI_CUSTOM_COMMAND)),
        json!({
            "type": "input",
            "id": CUSTOM_COMMAND,
            "placeholder": ctx.tr(UI_CUSTOM_COMMAND_HINT),
            "value": state.custom_draft.0,
        }),
        muted(ctx.tr(UI_CUSTOM_ARGS)),
        json!({
            "type": "input",
            "id": CUSTOM_ARGS,
            "multiline": true,
            "placeholder": ctx.tr(UI_CUSTOM_ARGS_HINT),
            "value": state.custom_draft.1,
        }),
    ]);
    let mut buttons = vec![save_node(ctx, state)];
    if !state.memory.custom_command.trim().is_empty() {
        buttons.push(button("customcancel".to_owned(), ctx.tr(UI_CANCEL), false));
    }
    nodes.push(json!({"type": "box", "direction": "row", "gap": 8, "children": buttons}));
    nodes
}

/// The stored command of the custom agent as a muted line.
fn custom_command_line(state: &State) -> Value {
    let launch = Launch {
        program: state.memory.custom_command.trim().to_owned(),
        args: state
            .memory
            .custom_args
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
        env: Vec::new(),
        input: String::new(),
    };
    muted(command_line(&launch, &[]))
}

/// The reason of a failure: its first line, cut when it is long.
fn reason(message: &str) -> String {
    let line = message
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    if line.chars().count() > MAX_REASON {
        line.chars().take(MAX_REASON).collect::<String>() + "…"
    } else {
        line.to_owned()
    }
}

/// A failure: what failed, its short reason, the button that connects again and the whole text
/// under Show details.
fn failure_nodes(ctx: &Ctx, state: &State, agent: &AgentInfo, message: &str) -> Vec<Value> {
    let short = reason(message);
    let title = ctx.format(UI_CONNECT_FAILED, &[("agent", &agent.name)]);
    let mut nodes = vec![json!({"type": "text", "text": title})];
    if !short.is_empty() {
        nodes.push(muted(short.clone()));
    }
    nodes.push(button("retry".to_owned(), ctx.tr(UI_RECONNECT), true));
    if message.trim() != short {
        nodes.push(json!({
            "type": "tabs",
            "kind": "accordion",
            "id": ERROR_DETAILS,
            "titles": [ctx.tr(UI_SHOW_DETAILS)],
            "selected": state.details_open.then_some(0),
            "children": [{"type": "text", "mono": true, "text": clip(message.trim(), 4000)}],
        }));
    }
    nodes
}

/// What the thread area shows when the agent is not ready for a chat. The icon of an empty chat
/// sits here too.
pub(super) fn center_node(ctx: &Ctx, state: &State) -> Value {
    if custom_setup_shown(state) {
        let form = custom_setup_nodes(ctx, state);
        return json!({"type": "box", "id": CENTER, "gap": 8, "children": form});
    }
    let agent = agents::find(&state.agents, &state.provider);
    let saved = agent.id == agents::CUSTOM;
    let mut children = Vec::new();
    if chat_empty(state) && !chat_compact(state) {
        children.push(icons::background(&agent));
    }
    match &state.phase {
        Phase::Ready => {
            if chat_empty(state) && saved {
                children.push(custom_command_line(state));
            }
        }
        Phase::Failed(_) if state.workspace.is_none() => {}
        Phase::Idle | Phase::Failed(_) => {
            if let Phase::Failed(message) = &state.phase {
                children.extend(failure_nodes(ctx, state, &agent, message));
            } else if state.workspace.is_some() {
                children.push(button("retry".to_owned(), ctx.tr(UI_RECONNECT), true));
            }
            if saved {
                children.push(custom_command_line(state));
                let mut edit = button("customedit".to_owned(), ctx.tr(UI_CUSTOM_EDIT), false);
                edit["icon"] = json!("winc:configure");
                children.push(edit);
            }
        }
        Phase::Working(step) => {
            children.push(json!({"type": "text", "text": step}));
            children.push(button("cancel".to_owned(), ctx.tr(UI_CANCEL), false));
        }
        Phase::NeedAuth => {
            if state.auth_run.is_some() {
                children.push(muted(ctx.tr(AUTH_RUNNING)));
            } else {
                let title = ctx.format(UI_SIGN_IN_TITLE, &[("agent", &agent.name)]);
                children.push(json!({"type": "text", "text": title}));
                children.extend(auth_nodes(ctx, state, &agent));
            }
        }
    }
    json!({"type": "box", "id": CENTER, "gap": 12, "align": "center", "children": children})
}
