//! The top bar and the view that stands in for the chat while the agent is not ready.

use super::*;

/// The width of the content of a panel that has not been resized.
const CONTENT_WIDTH: f64 = 380.0;
/// The size of the interface font for which [`text_width`] gives the width.
const DEFAULT_FONT: f64 = 13.0;
/// The least width that Winc gives the name of the agent, and the width of a button beside it with
/// its gap. Buttons that do not fit would take a second line.
const NAME_ROOM: f64 = 160.0;
const BUTTON_ROOM: f64 = 32.0;
/// The room that a closable tab takes beside its text (left pad + inline close button).
const TAB_ROOM: f64 = 32.0;
/// The least width of the text of a tab. With so many chats that not even this fits, the tabs
/// take more lines and their texts are at most `WRAPPED_TEXT` wide.
const LEAST_TEXT: f64 = 14.0;
const WRAPPED_TEXT: f64 = 60.0;

pub(super) fn head_node(ctx: &Ctx, state: &State) -> Value {
    let agent = agents::find(&state.agents, &state.provider);
    let status_note = match &state.phase {
        Phase::Idle => None,
        Phase::NeedsInstall => Some(ctx.tr(STATUS_NOT_INSTALLED)),
        Phase::Failed(_) if state.workspace.is_none() => None,
        Phase::Failed(_) => Some(ctx.tr(STATUS_IDLE)),
        Phase::Working(_) => None,
        Phase::NeedAuth => Some(ctx.tr(STATUS_AUTH)),
        Phase::Ready => state.waiting().map(|key| ctx.tr(key)),
    };
    let status_tip = match &state.phase {
        Phase::Idle => ctx.tr(STATUS_IDLE),
        Phase::NeedsInstall => ctx.tr(STATUS_NOT_INSTALLED),
        Phase::Failed(message) => message.clone(),
        Phase::Working(step) => step.clone(),
        Phase::NeedAuth => ctx.tr(STATUS_AUTH),
        Phase::Ready => ctx.tr(match state.waiting() {
            Some(waiting) => waiting,
            None if state.working() => STATUS_WORKING,
            None => STATUS_READY,
        }),
    };
    let mut tip = format!("{} · {} ({status_tip})", ctx.tr(UI_AGENT), agent.name);
    if let Some(title) = shown_title(state) {
        let title = crate::history::title_of(title);
        if !title.is_empty() {
            tip.push('\n');
            tip.push_str(&title);
        }
    }
    let ready = state.phase == Phase::Ready;
    let history_tip = if state.history_open {
        UI_BACK_TO_CHAT
    } else {
        UI_HISTORY
    };
    let history_on = state.history_open || ready;
    let (titles, active) = tab_titles(ctx);
    let mut left = vec![json!({
        "type": "button",
        "id": "agentbtn",
        "icon": agent.icon,
        "text": format!("{} ▾", agent.name),
        "subtle": true,
        "tooltip": cut_chars(&tip, MAX_TOOLTIP),
    })];
    if let Some(note) = status_note {
        left.push(muted(format!("· {note}")));
    }
    let mut children = vec![json!({"type": "box", "direction": "row", "gap": 6, "children": left})];
    let folders = state.history_open
        && (state.caps.load || state.caps.resume)
        && winc::answers(&ctx.host, "winc/openFolder");
    let mut buttons = if titles.len() == 1 { 3.0 } else { 2.0 };
    let mut fits = || {
        buttons += 1.0;
        panel_width(ctx) >= NAME_ROOM + BUTTON_ROOM * buttons
    };
    let crowded = folders && !fits();
    let place = (winc::answers(&ctx.host, "winc/showPage") && fits()).then(|| {
        let (tip, icon) = if winc::in_tab() {
            (UI_TO_PANEL, SHRINK_ICON)
        } else {
            (UI_TO_TAB, EXPAND_ICON)
        };
        icon_button("place", ctx.tr(tip), icon, false)
    });
    if winc::supports(&ctx.host, winc::REV_SELECTION) && !overlay(state) && fits() {
        children.push(disabled(
            icon_button("question", ctx.tr(UI_QUESTION), PREVIOUS_ICON, false),
            !chat::asked(state),
        ));
    }
    if folders {
        let tip = if state.history_all {
            UI_THIS_FOLDER
        } else {
            UI_ALL_FOLDERS
        };
        children.push(icon_button(
            "historyall",
            ctx.tr(tip),
            "winc:folder",
            state.history_all,
        ));
    }
    // With several chats each tab has a close button. In a narrow panel the folder button takes
    // the place of the dimmed one.
    if titles.len() == 1 && !crowded {
        children.push(disabled(
            icon_button("closechat", ctx.tr(UI_CLOSE_CHAT), CLOSE_ICON, false),
            state.history_open || state.mcp_open || state.connection.is_none() && unused(state),
        ));
    }
    children.extend([
        disabled(
            icon_button("new", ctx.tr(UI_NEW), "winc:add", false),
            unused(state),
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
    ]);
    children.extend(place);
    let working = matches!(state.phase, Phase::Working(_))
        || (ready && state.working())
        || (state.history_open && state.history_loading);
    let mut rows = vec![json!({"type": "box", "direction": "row", "gap": 4, "children": children})];
    if titles.len() > 1 {
        let empty = vec![json!({"type": "box", "gap": 0, "children": []}); titles.len()];
        rows.push(json!({
            "type": "tabs",
            "id": TABS,
            "bleed": true,
            "loading": working,
            "closable": true,
            "titles": titles,
            "selected": active,
            "children": empty,
        }));
    } else {
        let divider = if working {
            json!({"type": "progress", "value": null, "bleed": true})
        } else {
            json!({"type": "separator", "bleed": true})
        };
        rows.push(divider);
    }
    json!({"type": "box", "id": HEAD, "gap": 5, "children": rows})
}

fn width_of(chats: &chats::Chats) -> f64 {
    chats.place().width.unwrap_or(CONTENT_WIDTH)
}

/// The width of the content of the page.
pub(super) fn panel_width(ctx: &Ctx) -> f64 {
    width_of(&ctx.chats())
}

/// How much larger the interface font is than at its default size.
pub(super) fn font_scale(chats: &chats::Chats) -> f64 {
    chats.font.unwrap_or(DEFAULT_FONT) / DEFAULT_FONT
}

/// The titles of the chats and the index of the one that is shown. A full dot marks another chat
/// that waits for the user, an empty one another chat that works. The titles share the width of the
/// page, and only those longer than an equal share of what the others leave are cut.
fn tab_titles(ctx: &Ctx) -> (Vec<String>, usize) {
    let chats = ctx.chats();
    let (labels, active) = chats.labels();
    let tabs = labels.iter().enumerate().map(|(at, label)| {
        let mark = match (at == active, label.look, label.working) {
            (true, ..) | (_, false, false) => "",
            (_, true, _) => "● ",
            _ => "○ ",
        };
        let cleaned = label
            .title
            .as_deref()
            .map(crate::history::title_of)
            .filter(|t| !t.is_empty());
        let title = cleaned.unwrap_or_else(|| ctx.tr(UI_NEW));
        (mark, title)
    });
    let tabs: Vec<(&str, String)> = tabs.collect();
    let room = (width_of(&chats) - TAB_ROOM * tabs.len() as f64) / font_scale(&chats);
    let widths = tabs
        .iter()
        .map(|(mark, title)| text_width(mark) + text_width(title));
    let limit = share(widths.collect(), room);
    let titles = tabs
        .iter()
        .map(|(mark, title)| tab_text(mark, title, limit));
    (titles.collect(), active)
}

/// The most width that each text gets when texts of the `widths` share `room`.
pub(super) fn share(mut widths: Vec<f64>, mut room: f64) -> f64 {
    widths.sort_by(f64::total_cmp);
    for (at, width) in widths.iter().enumerate() {
        let equal = room / (widths.len() - at) as f64;
        if *width > equal {
            return if equal < LEAST_TEXT {
                WRAPPED_TEXT
            } else {
                equal
            };
        }
        room -= width;
    }
    f64::INFINITY
}

/// The title of a tab behind its mark, cut at `limit` pixels. When there is no room for the start of
/// the title, the mark stands alone, or the first letter without a mark.
pub(super) fn tab_text(mark: &str, title: &str, limit: f64) -> String {
    let room = limit - text_width(mark);
    if text_width(title) <= room {
        return format!("{mark}{title}");
    }
    let mut left = room - text_width("…");
    let start: String = title
        .chars()
        .take_while(|c| {
            left -= char_width(*c);
            left >= 0.0
        })
        .collect();
    match (start.trim_end(), mark.trim_end()) {
        ("", "") => title.chars().take(1).collect(),
        ("", mark) => mark.to_owned(),
        (start, _) => format!("{mark}{start}…"),
    }
}

/// The pixels that `text` takes at most in the interface font at its default size.
pub(super) fn text_width(text: &str) -> f64 {
    text.chars().map(char_width).sum()
}

fn char_width(c: char) -> f64 {
    match c {
        ' ' | '!' | '\'' | ',' | '.' | ':' | ';' | 'I' | 'i' | 'j' | 'l' | '|' => 4.0,
        '(' | ')' | '/' | '[' | '\\' | ']' | 'f' | 'r' | 't' | '{' | '}' => 5.0,
        '%' | '@' | 'M' | 'W' | 'm' | 'w' | '…' => 12.0,
        'a' | 'c' | 'e' | 'k' | 's' | 'v' | 'x' | 'y' | 'z' => 7.4,
        'A'..='Z' => 9.5,
        '\0'..='\x7f' => 8.0,
        '\u{80}'..='\u{10ff}' => 9.5,
        '\u{1f000}'..='\u{1ffff}' => 17.0,
        _ => 14.0,
    }
}

/// The sign in methods: a button for each with its description below. The button of a method that
/// runs in a terminal has the command as its tooltip.
fn auth_nodes(ctx: &Ctx, state: &State, agent: &AgentInfo) -> Vec<Value> {
    let mut children = Vec::new();
    for (at, method) in state.auth.iter().enumerate() {
        let mut lines = Vec::new();
        if !method.description.is_empty() {
            lines.push(muted(cut(&method.description, MAX_TEXT)));
        }
        let open = match &method.kind {
            AuthKind::Agent => button(format!("auth:{at}"), method.name.clone(), false),
            AuthKind::Terminal { args, .. } => {
                let mut open = button(format!("authrun:{at}"), method.name.clone(), false);
                open["icon"] = json!("winc:terminal");
                if let Some(launch) = &state.launch {
                    let command = command_line(launch, args);
                    open["tooltip"] = json!(cut_chars(&command, MAX_TOOLTIP));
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

/// Whether the setup view of a custom agent is shown.
pub fn custom_setup_shown(state: &State) -> bool {
    state.custom_draft.is_some()
}

/// The button that saves the custom agent. It needs a command.
pub(super) fn save_node(ctx: &Ctx, state: &State) -> Value {
    let command = state.custom_draft.as_ref().map(|custom| &custom.command);
    disabled(
        button(SAVE.to_owned(), ctx.tr(UI_CUSTOM_SAVE), true),
        command.is_none_or(|command| command.trim().is_empty()),
    )
}

/// The inputs for the name, the command and the arguments of a custom agent and its buttons.
fn custom_setup_nodes(ctx: &Ctx, state: &State, custom: &Custom) -> Vec<Value> {
    let field = |label: &str, input: Value| json!({"type": "box", "gap": 4, "children": [muted(ctx.tr(label)), input]});
    let mut head = vec![bold(ctx.tr(UI_CUSTOM_SETUP))];
    if state.connection.is_some() && state.provider == custom.id {
        head.push(muted(ctx.tr(UI_CUSTOM_RECONNECT_NOTE)));
    }
    let mut buttons = vec![
        save_node(ctx, state),
        subtle_button("customcancel".to_owned(), ctx.tr(UI_CANCEL)),
    ];
    if state.memory.custom(&custom.id).is_some() {
        buttons.push(subtle_button("customremove".to_owned(), ctx.tr(UI_REMOVE)));
    }
    vec![
        json!({"type": "box", "gap": 4, "children": head}),
        field(
            UI_CUSTOM_COMMAND,
            json!({
                "type": "input",
                "id": CUSTOM_COMMAND,
                "placeholder": ctx.tr(UI_CUSTOM_COMMAND_HINT),
                "value": custom.command,
            }),
        ),
        field(
            UI_CUSTOM_ARGS,
            json!({
                "type": "input",
                "id": CUSTOM_ARGS,
                "multiline": true,
                "placeholder": ctx.tr(UI_CUSTOM_ARGS_HINT),
                "value": custom.args,
            }),
        ),
        field(
            UI_CUSTOM_ENV,
            json!({
                "type": "input",
                "id": CUSTOM_ENV,
                "multiline": true,
                "placeholder": ctx.tr(UI_CUSTOM_ENV_HINT),
                "value": custom.env,
            }),
        ),
        field(
            UI_CUSTOM_NAME,
            json!({
                "type": "input",
                "id": CUSTOM_NAME,
                "placeholder": ctx.tr(UI_CUSTOM_NAME_HINT),
                "value": custom.name,
            }),
        ),
        json!({"type": "box", "direction": "row", "gap": 8, "children": buttons}),
    ]
}

/// The stored command of a custom agent as a muted line.
fn custom_command_line(custom: &Custom) -> Value {
    let launch = agents::custom_launch(custom);
    muted(cut(&command_line(&launch, &[]), MAX_TEXT))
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
            "kind": "disclosure",
            "id": ERROR_DETAILS,
            "titles": [ctx.tr(UI_SHOW_DETAILS)],
            "selected": state.details_open.then_some(0),
            "children": [{"type": "code", "text": cut_chars(message.trim(), MAX_NODE_TEXT)}],
        }));
    }
    nodes
}

/// What the thread area shows when the agent is not ready for a chat. The icon of an empty chat
/// sits here too.
pub(super) fn center_node(ctx: &Ctx, state: &State) -> Value {
    if let Some(custom) = &state.custom_draft {
        let form = custom_setup_nodes(ctx, state, custom);
        return json!({"type": "box", "id": CENTER, "gap": 12, "children": form});
    }
    let agent = agents::find(&state.agents, &state.provider);
    let custom = state.memory.custom(&agent.id);
    let mut children = Vec::new();
    if chat_empty(state) && !chat_compact(state) {
        children.push(icons::background(&agent));
    }
    match &state.phase {
        Phase::Ready => {
            if chat_empty(state) {
                children.extend(custom.map(custom_command_line));
            }
        }
        Phase::Failed(_) if state.workspace.is_none() => {}
        Phase::Idle | Phase::Failed(_) => {
            if let Phase::Failed(message) = &state.phase {
                children.extend(failure_nodes(ctx, state, &agent, message));
            } else if state.workspace.is_some() {
                children.push(button("retry".to_owned(), ctx.tr(UI_RECONNECT), true));
            }
            if state
                .workspace
                .as_ref()
                .is_some_and(|workspace| workspace.host.is_none())
                && agent.readiness() == Some(Readiness::OnPath)
            {
                children.push(subtle_button(
                    "install".to_owned(),
                    ctx.tr(UI_DOWNLOAD_INSTALL),
                ));
            }
            if let Some(custom) = custom {
                children.push(custom_command_line(custom));
                let id = format!("customedit:{}", custom.id);
                let mut edit = subtle_button(id, ctx.tr(UI_CUSTOM_EDIT));
                edit["icon"] = json!("winc:configure");
                children.push(edit);
            }
        }
        Phase::NeedsInstall => {
            let missing = match agent.readiness() {
                Some(Readiness::NeedsNode) => Some(("Node.js", REQUIRES_NODE)),
                Some(Readiness::NeedsNpm) => Some(("npm", ERROR_NO_NPM)),
                _ => None,
            };
            let is_npm = matches!(agent.source, agents::Source::Npm { .. });
            let adapted = agent.adapted();
            let title = if let Some((program, _)) = missing {
                let values = [("agent", &*agent.name), ("program", program)];
                ctx.format(UI_INSTALL_NEEDS, &values)
            } else if adapted.is_some() {
                ctx.format(UI_ADAPTER_NOT_INSTALLED, &[("agent", &agent.name)])
            } else {
                ctx.format(UI_NOT_INSTALLED, &[("agent", &agent.name)])
            };
            let note = if let Some((_, note)) = missing {
                ctx.tr(note)
            } else if let Some(program) = adapted {
                ctx.format(UI_INSTALL_ADAPTER_NOTE, &[("program", program)])
            } else if is_npm {
                ctx.tr(UI_INSTALL_NPM_NOTE)
            } else {
                ctx.tr(UI_INSTALL_DOWNLOAD_NOTE)
            };
            let action = if missing.is_some() {
                ctx.tr(UI_INSTALL_RETRY)
            } else if is_npm {
                ctx.tr(UI_INSTALL)
            } else {
                ctx.tr(UI_DOWNLOAD_INSTALL)
            };
            children.push(json!({"type": "text", "text": title}));
            if !agent.description.is_empty() {
                children.push(muted(cut_line(&agent.description, MAX_REASON)));
            }
            children.push(muted(note));
            children.push(json!({
                "type": "box",
                "direction": "row",
                "gap": 8,
                "children": [
                    button("install".to_owned(), action, true),
                    subtle_button("chooseagent".to_owned(), ctx.tr(UI_CHOOSE_OTHER)),
                ],
            }));
        }
        Phase::Working(step) => {
            children.push(muted(step.clone()));
            children.push(subtle_button("cancel".to_owned(), ctx.tr(UI_CANCEL)));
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
