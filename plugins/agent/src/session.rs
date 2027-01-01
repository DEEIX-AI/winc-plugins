//! Connecting to the agent, signing in, the session, the turns of the conversation and the
//! requests of the agent.

use std::io::ErrorKind;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use winc_plugin::Cancel;

use crate::acp::AuthKind;
use crate::acp::{self, AUTH_REQUIRED, AcpError, Choice, Connection, Incoming, METHOD_NOT_FOUND};
use crate::agents::{self, AgentInfo};
use crate::ask;
use crate::attach;
use crate::chats;
use crate::context;
use crate::files;
use crate::history;
use crate::mcp;
use crate::page;
use crate::permission;
use crate::picker;
use crate::remote;
use crate::review;
use crate::state::{
    Attachment, AuthRun, ContextItem, Ctx, Dirty, HistoryEntry, Item, Phase, Plan, State,
    Workspace, answer_cancelled,
};
use crate::store::{Custom, Memory, temp_suffix};
use crate::terminals;
use crate::text::*;
use crate::winc;

const CLIENT_NAME: &str = "winc-agent";
/// How long after Stop a stuck agent is restarted automatically if it ignores `session/cancel`.
const STOP_WAIT: Duration = Duration::from_secs(4);
/// Minimum gap before a second Stop click forces an immediate restart.
const STOP_FORCE_DEBOUNCE: Duration = Duration::from_millis(300);
/// How often the dots of the working line change.
const TICK: Duration = Duration::from_millis(400);

fn notice(state: &mut State, text: String, tone: &'static str) {
    state.items.push(Item::Notice { text, tone });
}

/// The tone of a notice of the agent, from the severity that it chose. Unknown severities and
/// the `info` of the protocol show as muted, like the notices of the plugin itself.
fn notice_tone(severity: &str) -> &'static str {
    match severity {
        "warning" => "warning",
        "error" => "error",
        _ => "muted",
    }
}

fn current(ctx: &Ctx, generation: u64) -> bool {
    ctx.lock().generation == generation
}

/// Starts the agent of the chosen provider and opens a session, asking for confirmation first
/// when the agent is not cached locally yet.
pub fn connect(ctx: &Ctx) {
    connect_with(ctx, false);
}

/// Downloads/installs the chosen agent if needed, persists it as the active provider, and starts
/// a session.
pub fn install_and_connect(ctx: &Ctx) {
    connect_with(ctx, true);
}

fn connect_with(ctx: &Ctx, allow_install: bool) {
    let (generation, agent, settings, workspace) = {
        let mut state = ctx.lock();
        let allowed = match state.phase {
            Phase::Idle | Phase::Failed(_) => true,
            Phase::NeedsInstall => allow_install,
            _ => false,
        };
        if !allowed {
            return;
        }
        let waiting = state.end_turn(false);
        let lost = state
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.host.clone())
            .filter(|_| state.link_lost);
        let Some(workspace) = state.workspace.clone() else {
            state.phase = Phase::Failed(ctx.tr(ERROR_NO_WORKSPACE));
            drop(state);
            answer_cancelled(waiting);
            page::touch(ctx, &[Dirty::Status, Dirty::Chat, Dirty::Actions]);
            return;
        };
        if let Some(host) = lost {
            state.phase = Phase::Failed(ctx.format(ERROR_CONNECTION, &[("host", &host)]));
            drop(state);
            answer_cancelled(waiting);
            page::touch(ctx, &Dirty::ALL);
            return;
        }
        let agent = agents::find(&state.agents, &state.provider);
        if !allow_install && agents::needs_install(&agent, &workspace) {
            state.phase = Phase::NeedsInstall;
            drop(state);
            answer_cancelled(waiting);
            page::touch(ctx, &Dirty::ALL);
            return;
        }
        state.generation += 1;
        state.phase = Phase::Working(match &workspace.host {
            Some(host) => ctx.format(STEP_REMOTE, &[("host", host)]),
            None => ctx.format(STEP_STARTING, &[("agent", &agent.name)]),
        });
        state.launch = None;
        state.auth.clear();
        state.choices.clear();
        state.bypass = false;
        state.usage = None;
        state.commands.clear();
        answer_cancelled(waiting);
        (state.generation, agent, state.settings.clone(), workspace)
    };
    page::touch(ctx, &Dirty::ALL);
    let ctx = ctx.clone();
    thread::spawn(move || {
        match establish(
            &ctx,
            generation,
            &agent,
            &settings,
            &workspace,
            allow_install,
        ) {
            Ok(()) | Err(agents::PrepareError::Cancelled) => {}
            Err(agents::PrepareError::NeedsInstall) => {
                let mut state = ctx.lock();
                if state.generation == generation {
                    state.phase = Phase::NeedsInstall;
                    drop(state);
                    page::touch(&ctx, &Dirty::ALL);
                }
            }
            Err(agents::PrepareError::Failed(message)) => fail(&ctx, generation, message),
        }
    });
}

pub(crate) fn set_working(ctx: &Ctx, generation: u64, text: String) {
    {
        let mut state = ctx.lock();
        if state.generation != generation || !matches!(state.phase, Phase::Working(_)) {
            return;
        }
        state.phase = Phase::Working(text);
    }
    page::touch(ctx, &[Dirty::Status]);
}

pub fn fail(ctx: &Ctx, generation: u64, message: String) {
    let (connection, released) = {
        let mut state = ctx.lock();
        if state.generation != generation {
            return;
        }
        state.phase = Phase::Failed(message);
        state.session = None;
        (state.connection.take(), state.retire_terminals())
    };
    terminals::release_all(ctx, released);
    if let Some(connection) = connection {
        connection.stop(None);
    }
    page::touch(ctx, &Dirty::ALL);
}

fn establish(
    ctx: &Ctx,
    generation: u64,
    agent: &AgentInfo,
    settings: &crate::state::Settings,
    workspace: &Workspace,
    allow_install: bool,
) -> Result<(), agents::PrepareError> {
    let report = |text: String| set_working(ctx, generation, text);
    let cancelled = || !current(ctx, generation);
    let launch = agents::prepare(ctx, agent, settings, allow_install, &report, &cancelled)?;
    {
        let mut state = ctx.lock();
        if state.generation != generation {
            return Ok(());
        }
        if state.memory.provider.as_deref() != Some(state.provider.as_str()) {
            let id = state.provider.clone();
            state.memory.update(|memory| memory.provider = Some(id));
        }
    }
    mcp::listen_early(ctx, workspace);
    // The local SSH, WSL or Docker process starts in the plugin folder.
    let (spawned, cwd) = match &workspace.host {
        Some(host) => (
            remote::wrap(host, &workspace.path, &launch),
            remote::local_dir(),
        ),
        None => (launch.clone(), workspace.path.clone()),
    };
    set_working(
        ctx,
        generation,
        ctx.format(STEP_STARTING, &[("agent", &agent.name)]),
    );
    let sink = {
        let ctx = ctx.clone();
        move |conn: &Arc<Connection>, message| incoming(&ctx, generation, conn, message)
    };
    let conn = Connection::spawn(&spawned, &cwd, sink).map_err(|error| {
        agents::PrepareError::Failed(if error.kind() == ErrorKind::NotFound {
            ctx.format(ERROR_NOT_FOUND, &[("program", &launch.program)])
        } else {
            ctx.format(
                ERROR_SPAWN,
                &[("program", &launch.program), ("error", &error.to_string())],
            )
        })
    })?;
    {
        let mut state = ctx.lock();
        if state.generation != generation {
            drop(state);
            conn.stop(None);
            return Ok(());
        }
        state.connection = Some(conn.clone());
        state.launch = Some(launch);
    }
    let init = conn
        .request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": {"readTextFile": true, "writeTextFile": true},
                    "terminal": true,
                    "auth": {"terminal": true},
                    "subagents": {},
                    "elicitation": {"form": {}},
                    "plan": {},
                    "session": {"promptSuggestions": {}, "notices": {}, "compaction": {}},
                },
                "clientInfo": {
                    "name": CLIENT_NAME,
                    "title": "Winc Agent",
                    "version": env!("CARGO_PKG_VERSION"),
                },
            }),
        )
        .map_err(|error| agents::PrepareError::Failed(describe(ctx, &conn, &error)))?;
    if init["protocolVersion"].as_u64() != Some(1) {
        let version = init["protocolVersion"].to_string();
        return Err(agents::PrepareError::Failed(
            ctx.format(ERROR_PROTOCOL, &[("version", &version)]),
        ));
    }
    {
        let mut state = ctx.lock();
        if state.generation != generation {
            return Ok(());
        }
        state.auth = acp::auth_methods(&init["authMethods"]);
        state.caps = acp::capabilities(&init);
        if !state.caps.image {
            if attach::clear(&mut state) {
                winc::set_input(&ctx.host, page::INPUT, &state.input);
            }
            for queued in &mut state.queue {
                queued.images.clear();
            }
            state
                .queue
                .retain(|queued| !queued.text.is_empty() || !queued.context.is_empty());
        }
    }
    open_session(ctx, generation, &conn).map_err(agents::PrepareError::Failed)
}

/// The message of a failed request. When the process has ended, the end of its error output
/// is added.
fn describe(ctx: &Ctx, conn: &Connection, error: &AcpError) -> String {
    if error.code != acp::CLOSED {
        return error.message.clone();
    }
    let output = conn.error_output();
    ctx.format(ERROR_EXITED, &[("output", agents::tail(&output, 600))])
        .trim()
        .to_owned()
}

/// Creates or resumes a session. The user is asked to sign in when the agent needs it.
pub fn open_session(ctx: &Ctx, generation: u64, conn: &Arc<Connection>) -> Result<(), String> {
    let (workspace, memory, provider_id) = {
        let state = ctx.lock();
        (
            state
                .workspace
                .as_ref()
                .map(|workspace| workspace.path.clone())
                .unwrap_or_default(),
            state.memory.clone(),
            state.provider.clone(),
        )
    };
    if history::open_initial(ctx, generation, conn, &workspace) {
        return Ok(());
    }
    let reply = mcp::open_session(ctx, conn, "session/new", json!({"cwd": workspace}));
    let result = match reply {
        Ok(result) => result,
        Err(error) if error.code == AUTH_REQUIRED && !ctx.lock().auth.is_empty() => {
            let mut state = ctx.lock();
            if state.generation == generation {
                state.phase = Phase::NeedAuth;
                drop(state);
                page::touch(ctx, &Dirty::ALL);
            }
            return Ok(());
        }
        Err(error) => return Err(describe(ctx, conn, &error)),
    };
    let Some(session) = result["sessionId"].as_str() else {
        return Err(ctx.tr(ERROR_NO_SESSION));
    };
    let mut choices = acp::config_options(&result["configOptions"]);
    if choices.is_empty()
        && let Some(modes) = acp::session_modes(&result["modes"])
    {
        choices.push(modes);
    }
    apply_memory(conn, session, &memory, &provider_id, &mut choices);
    {
        let mut state = ctx.lock();
        if state.generation != generation || state.connection.is_none() {
            return Ok(());
        }
        if state.conversation_shown() {
            let text = ctx.tr(NOTICE_RECONNECTED);
            notice(&mut state, text, "warning");
        }
        state.session = Some(session.to_owned());
        state.session_title = None;
        state.choices = choices;
        state.phase = Phase::Ready;
    }
    history::note_session(ctx, session);
    page::touch(ctx, &Dirty::ALL);
    let resume = ctx.lock().resume.take();
    match resume {
        Some(entry) => history::open(ctx, entry),
        None => send_next(ctx),
    }
    Ok(())
}

/// Sets the values the user chose earlier for this provider. The model comes first, because the
/// agent may offer other options for another model.
pub fn apply_memory(
    conn: &Connection,
    session: &str,
    memory: &Memory,
    provider_id: &str,
    choices: &mut Vec<Choice>,
) {
    let mut seen: Vec<String> = Vec::new();
    while let Some(at) = (0..choices.len())
        .filter(|at| !seen.contains(&choices[*at].id))
        .min_by_key(|at| choices[*at].category.as_deref() != Some("model"))
    {
        seen.push(choices[at].id.clone());
        let Some(wanted) = memory.choice(provider_id, &choices[at].id) else {
            continue;
        };
        let choice = &choices[at];
        if choice.current == wanted || !choice.values.iter().any(|(value, _)| value == wanted) {
            continue;
        }
        match set_value(conn, session, choice, wanted) {
            Ok(Some(all)) => *choices = all,
            Ok(None) => wanted.clone_into(&mut choices[at].current),
            Err(_) => {}
        }
    }
}

/// Sets a value. The result is the new list of options, or `None` when the value was set
/// with `session/set_mode` or the agent did not send the list.
fn set_value(
    conn: &Connection,
    session: &str,
    choice: &Choice,
    value: &str,
) -> Result<Option<Vec<Choice>>, AcpError> {
    if choice.legacy_mode {
        conn.request(
            "session/set_mode",
            json!({"sessionId": session, "modeId": value}),
        )?;
        return Ok(None);
    }
    let result = conn.request(
        "session/set_config_option",
        json!({"sessionId": session, "configId": choice.id, "value": value}),
    )?;
    let all = acp::config_options(&result["configOptions"]);
    Ok((!all.is_empty()).then_some(all))
}

/// Stops the agent and forgets its session. The conversation stays.
pub fn dispose(ctx: &Ctx) {
    let (connection, turn, waiting, released, auth) = {
        let mut state = ctx.lock();
        state.generation += 1;
        let working = state.working();
        let turn = state.session.take().filter(|_| working);
        state.auth.clear();
        state.choices.clear();
        state.bypass = false;
        state.usage = None;
        state.commands.clear();
        state.launch = None;
        state.replaying = false;
        state.phase = Phase::Idle;
        let auth = state.auth_run.take().and_then(|run| run.terminal);
        let mut waiting = state.end_turn(false);
        waiting.extend(state.lose_subagents());
        (
            state.connection.take(),
            turn,
            waiting,
            state.retire_terminals(),
            auth,
        )
    };
    answer_cancelled(waiting);
    terminals::release_all(ctx, released.into_iter().chain(auth).collect());
    if let Some(connection) = connection {
        connection.stop(turn);
    }
}

/// Switches between the picker and the chat. The search box of the picker takes the focus and the
/// current agent is highlighted.
pub fn toggle_picker(ctx: &Ctx) {
    let (picking, row) = {
        let mut state = ctx.lock();
        state.picking = !state.picking;
        state.history_open = false;
        state.mcp_open = false;
        state.confirm = None;
        state.filter.clear();
        state.picker_at = picker::choices(&state)
            .iter()
            .position(|agent| agent.id == state.provider)
            .unwrap_or(0);
        (state.picking, format!("pick:{}", state.provider))
    };
    page::render(ctx);
    if picking {
        let _ = winc::focus_input(&ctx.host, &Cancel::default(), page::FILTER);
        winc::reveal(&ctx.host, &row);
    } else {
        page::focus_input(ctx);
    }
}

pub fn clear_overlays(state: &mut State) {
    state.picking = false;
    state.mcp_open = false;
    state.history_open = false;
    state.history_detail = None;
    state.confirm = None;
}

/// Closes the picker or the history and shows the chat.
pub fn close_view(ctx: &Ctx) {
    clear_overlays(&mut ctx.lock());
    page::render(ctx);
    page::focus_input(ctx);
}

/// Closes an open overlay view (picker/history/confirm) or floating dock popover on Escape.
pub fn escape(ctx: &Ctx) {
    let (overlay, dock) = {
        let mut state = ctx.lock();
        if page::overlay(&state) || state.confirm.is_some() {
            clear_overlays(&mut state);
            (true, false)
        } else if state.plan_open || state.changes_open {
            state.plan_open = false;
            state.changes_open = false;
            (false, true)
        } else {
            (false, false)
        }
    };
    if overlay {
        page::render(ctx);
        page::focus_input(ctx);
    } else if dock {
        page::touch(ctx, &[Dirty::Plan]);
    }
}

/// Closes the picker and switches to the agent `id`, which continues the past session `resume`.
pub fn pick_agent(ctx: &Ctx, id: &str, resume: Option<HistoryEntry>) {
    let known = {
        let mut state = ctx.lock();
        let known = state.agents.iter().any(|agent| agent.id == id);
        if known {
            state.picking = false;
            state.history_open = false;
            state.confirm = None;
            state.custom_draft = None;
            state.filter.clear();
            state.picker_at = 0;
        }
        known
    };
    if known {
        select_provider(ctx, id);
        if resume.is_some() {
            ctx.lock().resume = resume;
        }
        connect(ctx);
        page::render(ctx);
        page::focus_input(ctx);
    }
}

/// Switches to the agent `id`. Remembered preference is updated once the agent actually connects
/// (after any install confirmation), so browsing an uncached agent never overwrites the default.
fn select_provider(ctx: &Ctx, id: &str) {
    if ctx.lock().provider == id {
        return;
    }
    dispose(ctx);
    let mut state = ctx.lock();
    state.provider = id.to_owned();
    state.custom_draft = None;
    let waiting = state.reset_chat();
    answer_cancelled(waiting);
}

/// Shows the setup view of the custom agent `id`, or of a new one.
pub fn edit_custom(ctx: &Ctx, id: Option<&str>) {
    {
        let mut state = ctx.lock();
        let known = id.and_then(|id| state.memory.custom(id)).cloned();
        state.custom_draft = Some(known.unwrap_or_else(|| Custom {
            id: format!("{}:{}", agents::CUSTOM, temp_suffix()),
            ..Custom::default()
        }));
        clear_overlays(&mut state);
        state.viewing = None;
    }
    page::render(ctx);
}

/// Leaves the setup view of a custom agent without storing anything.
pub fn cancel_custom(ctx: &Ctx) {
    {
        let mut state = ctx.lock();
        state.custom_draft = None;
        state.confirm = None;
    }
    page::touch(ctx, &Dirty::ALL);
}

/// Stores the custom agent of the setup view. A new one is picked. The chat starts the agent it
/// uses again when that has another command or does not run. Nothing happens while the command is
/// empty.
pub fn save_custom(ctx: &Ctx) {
    let (id, new, again) = {
        let mut state = ctx.lock();
        let Some(mut custom) = state.custom_draft.clone() else {
            return;
        };
        for text in [&mut custom.name, &mut custom.command] {
            *text = text.trim().to_owned();
        }
        if custom.command.is_empty() {
            return;
        }
        let known = state.memory.custom(&custom.id);
        let new = known.is_none();
        let changed = known.is_none_or(|known| {
            known.command != custom.command || known.args != custom.args || known.env != custom.env
        });
        let running = matches!(
            state.phase,
            Phase::Ready | Phase::Working(_) | Phase::NeedAuth
        );
        let id = custom.id.clone();
        let again = state.provider == id && (changed || !running);
        state.custom_draft = None;
        state.confirm = None;
        state.memory.update(|memory| memory.save_custom(custom));
        (id, new, again)
    };
    agents::publish_customs(ctx);
    if new {
        chats::pick_agent(ctx, &id);
    } else {
        if again {
            restart(ctx);
        }
        page::touch(ctx, &Dirty::ALL);
    }
}

/// Forgets the custom agent of the setup view and ends the chats that use it. The picker shows
/// when this chat did.
pub fn remove_custom(ctx: &Ctx) {
    let Some(custom) = ctx.lock().custom_draft.take() else {
        return;
    };
    let id = custom.id;
    let used = {
        let mut state = ctx.lock();
        state.memory.update(|memory| memory.remove_custom(&id));
        state.provider == id
    };
    for chat in chats::all(ctx) {
        if chat.lock().provider == id {
            select_provider(&chat, agents::DEFAULT_AGENT);
            page::touch(&chat, &Dirty::ALL);
        }
    }
    agents::publish_customs(ctx);
    if used {
        toggle_picker(ctx);
    } else {
        page::touch(ctx, &Dirty::ALL);
    }
}

/// Stops the agent and starts it again.
pub fn restart(ctx: &Ctx) {
    dispose(ctx);
    connect(ctx);
}

/// Gives up on the connection in progress.
pub fn cancel_connect(ctx: &Ctx) {
    dispose(ctx);
    {
        let mut state = ctx.lock();
        if let Some(workspace) = &state.workspace {
            let agent = agents::find(&state.agents, &state.provider);
            if agents::needs_install(&agent, workspace) {
                state.phase = Phase::NeedsInstall;
            }
        }
    }
    page::touch(ctx, &Dirty::ALL);
}

/// Closes a session that the chat has left. The reply is not awaited.
pub fn close_session(conn: &Arc<Connection>, session: String) {
    let conn = conn.clone();
    thread::spawn(move || conn.request("session/close", json!({"sessionId": session})));
}

/// Signs in with the method `at` of the agent, which signs in itself.
pub fn authenticate(ctx: &Ctx, at: usize) {
    let (conn, generation, method) = {
        let mut state = ctx.lock();
        let (Phase::NeedAuth, None, Some(conn), Some(method)) = (
            &state.phase,
            &state.auth_run,
            state.connection.clone(),
            state.auth.get(at).cloned(),
        ) else {
            return;
        };
        state.phase = Phase::Working(ctx.format(STEP_SIGN_IN, &[("name", &method.name)]));
        (conn, state.generation, method)
    };
    page::touch(ctx, &Dirty::ALL);
    let ctx = ctx.clone();
    thread::spawn(
        move || match conn.request("authenticate", json!({"methodId": method.id})) {
            Ok(_) => {
                set_working(&ctx, generation, ctx.tr(STEP_SESSION));
                if let Err(message) = open_session(&ctx, generation, &conn) {
                    fail(&ctx, generation, message);
                }
            }
            Err(error) => {
                let message = describe(&ctx, &conn, &error);
                let mut state = ctx.lock();
                if state.generation != generation {
                    return;
                }
                state.phase = Phase::NeedAuth;
                let text = ctx.format(ERROR_SIGN_IN, &[("message", &message)]);
                notice(&mut state, text, "error");
                drop(state);
                page::touch(&ctx, &Dirty::ALL);
            }
        },
    );
}

/// Runs the sign in command of the method `at` in a Winc terminal. When the command ends, the
/// agent is started again.
pub fn run_auth_terminal(ctx: &Ctx, at: usize) {
    let (generation, argv, env, workspace, title) = {
        let mut state = ctx.lock();
        let method = state.auth.get(at);
        let (Phase::NeedAuth, None, Some(launch), Some((AuthKind::Terminal { args, env }, name))) = (
            &state.phase,
            &state.auth_run,
            &state.launch,
            method.map(|method| (&method.kind, &method.name)),
        ) else {
            return;
        };
        let argv: Vec<String> = std::iter::once(&launch.program)
            .chain(&launch.args)
            .chain(args)
            .cloned()
            .collect();
        let env = env.clone();
        let title = name.clone();
        let workspace = state
            .workspace
            .clone()
            .unwrap_or_else(|| Workspace::local(""));
        state.auth_run = Some(AuthRun { terminal: None });
        (state.generation, argv, env, workspace, title)
    };
    page::touch(ctx, &[Dirty::Status]);
    let env: Vec<(String, String)> = env
        .into_iter()
        .filter(|(name, _)| {
            !["PATH", "HOME", "USERPROFILE"]
                .iter()
                .any(|known| known.eq_ignore_ascii_case(name))
        })
        .collect();
    // Winc opens local terminals, so run remote sign-in commands through SSH, WSL or Docker.
    let (argv, cwd, env) = match &workspace.host {
        Some(host) => (
            remote::words_argv(host, &workspace.path, &argv, &env),
            remote::local_dir(),
            Vec::new(),
        ),
        None => (argv, workspace.path.clone(), env),
    };
    let launch = winc::Launch {
        argv: &argv,
        cwd: &cwd,
        env: &env,
        title: &title,
        show: true,
    };
    let cancel = Cancel::default();
    let id = match winc::open_terminal(&ctx.host, &cancel, &launch) {
        Ok(id) => id,
        Err(error) => {
            if current(ctx, generation) {
                ctx.lock().auth_run = None;
                terminals::report(ctx, &error);
                page::touch(ctx, &[Dirty::Status]);
            }
            return;
        }
    };
    let kept = {
        let mut state = ctx.lock();
        let kept = state.generation == generation;
        if kept {
            state.auth_run = Some(AuthRun { terminal: Some(id) });
        }
        kept
    };
    if !kept {
        let _ = winc::release_terminal(&ctx.host, &cancel, id);
        return;
    }
    let ended = winc::wait_terminal(&ctx.host, &cancel, id);
    let _ = winc::release_terminal(&ctx.host, &cancel, id);
    if !current(ctx, generation) {
        return;
    }
    ctx.lock().auth_run = None;
    match ended {
        Ok(_) => restart(ctx),
        Err(error) => {
            let text = ctx.format(ERROR_REQUEST, &[("message", &error.message)]);
            notice(&mut ctx.lock(), text, "error");
            page::touch(ctx, &Dirty::ALL);
        }
    }
}

/// Changes the value of the `at`th session option to its `value_at`th value.
pub fn set_choice(ctx: &Ctx, at: usize, value_at: usize) {
    let (conn, session, choice, provider_id, generation) = {
        let state = ctx.lock();
        let (Some(conn), Some(session), Some(choice)) = (
            state.connection.clone(),
            state.session.clone(),
            state.choices.get(at).cloned(),
        ) else {
            return;
        };
        (
            conn,
            session,
            choice,
            state.provider.clone(),
            state.generation,
        )
    };
    let Some((value, _)) = choice.values.get(value_at).cloned() else {
        return;
    };
    if let Some(known) = ctx.lock().choices.iter_mut().find(|c| c.id == choice.id) {
        known.current.clone_from(&value);
    }
    page::touch(ctx, &[Dirty::Actions]);
    thread::spawn({
        let ctx = ctx.clone();
        move || {
            let result = set_value(&conn, &session, &choice, &value);
            {
                let mut state = ctx.lock();
                if state.generation != generation {
                    return;
                }
                match result {
                    Ok(all) => {
                        match all {
                            Some(all) => state.choices = all,
                            None => {
                                if let Some(known) =
                                    state.choices.iter_mut().find(|c| c.id == choice.id)
                                {
                                    known.current.clone_from(&value);
                                }
                            }
                        }
                        // The mode decides what the agent may do unasked, so it holds for one
                        // chat only.
                        if choice.category.as_deref() != Some("mode") {
                            state
                                .memory
                                .update(|memory| memory.remember(&provider_id, &choice.id, &value));
                        }
                    }
                    Err(error) => {
                        if let Some(known) = state
                            .choices
                            .iter_mut()
                            .find(|c| c.id == choice.id && c.current == value)
                        {
                            known.current.clone_from(&choice.current);
                        }
                        let text = ctx.format(
                            ERROR_OPTION,
                            &[("name", &choice.name), ("message", &error.message)],
                        );
                        notice(&mut state, text, "error");
                    }
                }
            }
            page::touch(&ctx, &[Dirty::Actions, Dirty::Chat]);
        }
    });
}

fn context_block(ctx: &Ctx, cancel: &Cancel, workspace: &str) -> String {
    let host = ctx.lock().workspace.as_ref().and_then(|w| w.host.clone());
    let editor = winc::get_editor(&ctx.host, cancel)
        .ok()
        .flatten()
        .filter(|editor| editor.host == host);
    let mut lines = vec!["<context>".to_owned(), format!("Workspace: {workspace}")];
    match editor.as_ref().and_then(|e| e.path.as_deref()) {
        Some(path) => lines.push(format!("Active file: {path}")),
        None => lines.push("Active file: none".to_owned()),
    }
    if let Some((start, end)) = editor.and_then(|e| e.selection).filter(|(a, b)| a != b) {
        lines.push(format!(
            "Selection: {}:{} to {}:{}",
            start.line, start.column, end.line, end.column
        ));
    }
    lines.push("</context>".to_owned());
    lines.join("\n")
}

/// A turn that has been recorded in the state and is about to be sent to the agent.
struct Turn {
    conn: Arc<Connection>,
    session: String,
    generation: u64,
    workspace: String,
    draft: Draft,
    /// The number of chat entries before the message.
    before: usize,
    /// Whether the agent takes resources with their text in a prompt.
    embedded: bool,
}

/// A message that is not sent yet: its text, images and code.
type Draft = (String, Vec<Attachment>, Vec<ContextItem>);

/// Adds a message of the user to the chat.
fn show_message(state: &mut State, (text, images, context): &Draft) {
    if !text.is_empty() || !images.is_empty() || !context.is_empty() {
        state.items.push(Item::User(text.clone()));
    }
    let unnamed = context::unnamed(context, text);
    if !unnamed.is_empty() {
        state.items.push(Item::Context(unnamed));
    }
    for image in images {
        let pic = image.pic.clone();
        state.items.push(Item::Image { pic, user: true });
    }
}

/// The folder of the chat as the agent is told.
fn workspace_name(state: &State) -> String {
    (state.workspace.as_ref())
        .map(|workspace| match &workspace.host {
            Some(host) => format!("{} on {host}", workspace.path),
            None => workspace.path.clone(),
        })
        .unwrap_or_default()
}

/// The content of the message `draft` for the agent.
fn prompt_of(
    ctx: &Ctx,
    (text, images, items): &Draft,
    embedded: bool,
    workspace: &str,
) -> Vec<Value> {
    let mut prompt = Vec::new();
    if !text.is_empty() {
        prompt.push(json!({"type": "text", "text": text}));
    }
    for image in images {
        prompt.push(json!({"type": "image", "data": image.data, "mimeType": image.mime}));
    }
    prompt.extend(context::blocks(items, embedded));
    // A command of the agent takes the text after its name as arguments.
    if !text.starts_with('/') {
        let context = context_block(ctx, &Cancel::default(), workspace);
        prompt.push(json!({"type": "text", "text": context}));
    }
    prompt
}

/// Records the start of a turn with the message `draft`. A finished plan leaves the chat. The
/// message is handed back when no session is open.
fn begin(state: &mut State, draft: Draft) -> Result<Turn, Draft> {
    let (Some(conn), Some(session)) = (state.connection.clone(), state.session.clone()) else {
        return Err(draft);
    };
    let text = &draft.0;
    state.items.retain(|item| {
        !matches!(
            item,
            Item::Plan(plan)
                if plan.content.is_some()
                    || plan.entries.iter().all(|e| e.status == "completed")
        )
    });
    state.prompting = true;
    state.suggestion = None;
    state.turn += 1;
    state.turn_tools = state.tools.len();
    state.dots = 0;
    state.shown_end = None;
    state.question = None;
    let before = state.items.len();
    let title = history::title_of(text);
    if state.session_title.is_none() && !title.is_empty() {
        state.session_title = Some(title);
    }
    show_message(state, &draft);
    Ok(Turn {
        conn,
        session,
        generation: state.generation,
        workspace: workspace_name(state),
        draft,
        before,
        embedded: state.caps.embedded_context,
    })
}

/// Sends a recorded turn to the agent and handles the end of it.
fn run_turn(ctx: &Ctx, turn: Turn) {
    page::touch(
        ctx,
        &[
            Dirty::Chat,
            Dirty::Plan,
            Dirty::Actions,
            Dirty::Status,
            Dirty::Commands,
            Dirty::Attachments,
        ],
    );
    history::note_title(ctx);
    start_ticker(ctx);
    let Turn {
        conn,
        session,
        generation,
        workspace,
        draft,
        before,
        embedded,
    } = turn;
    let ctx = ctx.clone();
    thread::spawn(move || {
        let prompt = prompt_of(&ctx, &draft, embedded, &workspace);
        let result = conn.request(
            "session/prompt",
            json!({"sessionId": session, "prompt": prompt}),
        );
        finish_turn(&ctx, generation, &session, &conn, (draft, before), result);
    });
}

/// Starts the timer that redraws the line with moving dots every [`TICK`], unless it already
/// runs. That line is the working line or the title of a streaming thought. The timer ends when
/// no such line is shown, the turn has ended or the page is closed.
fn start_ticker(ctx: &Ctx) {
    {
        let mut state = ctx.lock();
        if std::mem::replace(&mut state.ticker, true) {
            return;
        }
    }
    let ctx = ctx.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(TICK);
            let _drawing = page::drawing();
            let line = {
                let mut state = ctx.lock();
                if !page::animating(&ctx, &state) {
                    state.ticker = false;
                    return;
                }
                state.dots = (state.dots + 1) % 4;
                page::tick_node(&ctx, &state)
            };
            if let Some((id, node)) = line {
                winc::update(&ctx.host, &id, node);
            }
        }
    });
}

/// Starts the timer again when a line with moving dots is shown without one, as after the page
/// has been drawn again.
pub fn resume_ticker(ctx: &Ctx) {
    let due = {
        let state = ctx.lock();
        page::animating(ctx, &state) && !state.ticker
    };
    if due {
        start_ticker(ctx);
    }
}

/// Handles `winc/connectionChanged` for the remote workspace. A lost or stalled
/// connection ends the agent and shows an error.
pub fn link_changed(ctx: &Ctx, host: &str, link: &str) {
    let lost = matches!(link, "lost" | "stalled");
    let running = {
        let mut state = ctx.lock();
        if state.workspace.as_ref().and_then(|w| w.host.as_deref()) != Some(host) {
            return;
        }
        state.link_lost = lost;
        lost && !matches!(state.phase, Phase::Idle | Phase::NeedsInstall)
    };
    if lost {
        crate::folder_server::stop_listening(host);
    }
    if running {
        dispose(ctx);
        ctx.lock().phase = Phase::Failed(ctx.format(ERROR_CONNECTION, &[("host", host)]));
        page::touch(ctx, &Dirty::ALL);
    }
}

/// Sends `text` as the next message of the conversation. While the agent works, the message
/// waits in the queue. Messages that were paused before stay paused.
pub fn send(ctx: &Ctx, text: &str) {
    let mut text = text.trim().to_owned();
    let turn = {
        let mut state = ctx.lock();
        if !page::composer_open(&state) {
            return;
        }
        if text.is_empty() && state.attachments.is_empty() && state.context.is_empty() {
            return;
        }
        let images = attach::take(&mut state, &mut text);
        let context = context::take(&mut state, &text);
        state.input.clear();
        if state.phase == Phase::Ready && !state.prompting {
            match begin(&mut state, (text, images, context)) {
                Ok(turn) => Some(turn),
                Err((text, images, context)) => {
                    state.enqueue(text, images, context);
                    None
                }
            }
        } else {
            let id = state.enqueue(text, images, context);
            if state.stop_sent.is_some() {
                state.send_now.get_or_insert(id);
            }
            None
        }
    };
    winc::set_input(&ctx.host, page::INPUT, "");
    match turn {
        Some(turn) => run_turn(ctx, turn),
        None => page::touch(ctx, &[Dirty::Chat, Dirty::Commands, Dirty::Attachments]),
    }
    page::focus_input(ctx);
}

/// Sends the next queued message when the agent is ready and idle.
pub fn send_next(ctx: &Ctx) {
    let turn = {
        let mut state = ctx.lock();
        if state.phase != Phase::Ready || state.prompting {
            return;
        }
        let Some(queued) = state.next_queued() else {
            return;
        };
        match begin(&mut state, (queued.text, queued.images, queued.context)) {
            Ok(turn) => turn,
            Err((text, images, context)) => {
                state.enqueue(text, images, context);
                return;
            }
        }
    };
    run_turn(ctx, turn);
}

/// Sends the queued message `id` first and ends the pause of the queue. A running turn is
/// cancelled and the message goes out once that turn has ended.
pub fn send_now(ctx: &Ctx, id: u64) {
    let running = {
        let mut state = ctx.lock();
        if state.phase != Phase::Ready || !state.queue.iter().any(|queued| queued.id == id) {
            return;
        }
        state.send_now = Some(id);
        state.paused = 0;
        state.prompting
    };
    if running {
        cancel_turn(ctx);
    } else {
        send_next(ctx);
    }
}

/// Adds the queued message `id` to the running turn. It stays in the queue when the turn cannot
/// take it.
pub fn steer(ctx: &Ctx, id: u64) {
    let (conn, session, draft, embedded, workspace) = {
        let mut state = ctx.lock();
        let at = state.queue.iter().position(|queued| queued.id == id);
        let Some(at) = at.filter(|at| {
            let queued = &state.queue[*at];
            !queued.steering && page::can_steer(&state, queued)
        }) else {
            return;
        };
        let (Some(conn), Some(session)) = (state.connection.clone(), state.session.clone()) else {
            return;
        };
        let queued = &mut state.queue[at];
        queued.steering = true;
        let draft: Draft = (
            queued.text.clone(),
            queued.images.clone(),
            queued.context.clone(),
        );
        let embedded = state.caps.embedded_context;
        let workspace = workspace_name(&state);
        (conn, session, draft, embedded, workspace)
    };
    page::touch(ctx, &[Dirty::Chat]);
    let result = conn.request(
        "_session/steering",
        json!({
            "sessionId": session,
            "prompt": prompt_of(ctx, &draft, embedded, &workspace),
            "_meta": {"steering": {"idleBehavior": "promptRequired"}},
        }),
    );
    let taken = result.as_ref().is_ok_and(|reply| {
        matches!(
            reply["outcome"].as_str(),
            Some("injected" | "startedNewTurn")
        )
    });
    {
        let mut state = ctx.lock();
        let Some(at) = state.queue.iter().position(|queued| queued.id == id) else {
            return;
        };
        if taken {
            state.queue.remove(at);
            show_message(&mut state, &draft);
        } else {
            state.queue[at].steering = false;
            match result {
                Err(error) if error.code == acp::CLOSED => {}
                Err(error) => {
                    let text = ctx.format(ERROR_REQUEST, &[("message", &error.message)]);
                    notice(&mut state, text, "error");
                }
                Ok(_) if state.prompting => {
                    notice(&mut state, ctx.tr(NOTICE_NOT_STEERED), "muted");
                }
                Ok(_) => {}
            }
        }
    }
    page::touch(ctx, &[Dirty::Chat]);
    send_next(ctx);
}

/// The most characters that Winc puts into an input.
pub const MAX_INPUT: usize = 10_000;

/// The messages of the user in the chat without the names of their images, the newest first and
/// each text once.
fn sent(state: &State) -> Vec<String> {
    let mut texts: Vec<String> = Vec::new();
    for item in state.items.iter().rev() {
        if let Item::User(text) = item {
            let text = attach::without_names(text);
            if !text.is_empty() && !texts.contains(&text) && text.chars().count() <= MAX_INPUT {
                texts.push(text);
            }
        }
    }
    texts
}

/// Whether Up and Down go through the sent messages: the input is empty or shows one of them.
pub fn recalls(state: &State) -> bool {
    let mut users = state.items.iter().filter_map(|item| match item {
        Item::User(text) => Some(text),
        _ => None,
    });
    if state.input.is_empty() {
        return users.next().is_some();
    }
    users.any(|text| {
        text.len() >= state.input.len()
            && text.starts_with(['[', state.input.chars().next().unwrap_or_default()])
            && attach::without_names(text) == state.input
    })
}

/// Puts the sent message before the one in the input into it, or the one after it when `down` is
/// set. The input is empty after the newest one.
pub fn recall(ctx: &Ctx, down: bool) {
    let text = {
        let mut state = ctx.lock();
        let mut texts = sent(&state);
        let at = texts.iter().position(|text| *text == state.input);
        let next = match (at, down) {
            (None, false) if state.input.is_empty() => 0,
            (Some(at), false) if at + 1 < texts.len() => at + 1,
            (Some(at), true) if at > 0 => at - 1,
            (Some(_), true) => {
                texts = vec![String::new()];
                0
            }
            _ => return,
        };
        if next >= texts.len() {
            return;
        }
        state.input = texts.swap_remove(next);
        state.slash_closed = true;
        state.input.clone()
    };
    winc::set_input(&ctx.host, page::INPUT, &text);
    page::touch(ctx, &[Dirty::Commands]);
}

/// Puts the suggested message into the input. `false` when none is shown.
pub fn take_suggestion(ctx: &Ctx) -> bool {
    let text = {
        let mut state = ctx.lock();
        let Some(text) = page::suggestion(ctx, &state).map(str::to_owned) else {
            return false;
        };
        state.input.clone_from(&text);
        text
    };
    winc::set_input(&ctx.host, page::INPUT, &text);
    page::touch(ctx, &[Dirty::Commands]);
    page::focus_input(ctx);
    true
}

/// Removes the queued message `id`.
pub fn unqueue(ctx: &Ctx, id: u64) {
    {
        let mut state = ctx.lock();
        state.queue.retain(|queued| queued.id != id);
        if state.send_now == Some(id) {
            state.send_now = None;
        }
    }
    page::touch(ctx, &[Dirty::Chat]);
}

/// Handles the end of a turn. When the agent wants the user to sign in first, the message
/// `draft` leaves the chat, which had `before` entries, and is the next one to be sent. After a
/// tool call the entries stay and the message waits for the user, so that nothing runs twice.
fn finish_turn(
    ctx: &Ctx,
    generation: u64,
    session: &str,
    conn: &Connection,
    (draft, before): (Draft, usize),
    result: Result<Value, AcpError>,
) {
    // A closed connection takes no message, and the queue waits for the next one.
    let open = !matches!(&result, Err(error) if error.code == acp::CLOSED);
    let waiting = {
        let mut state = ctx.lock();
        if state.generation != generation || state.session.as_deref() != Some(session) {
            return;
        }
        let mut done = false;
        match result {
            Ok(reply) => {
                let stop = reply["stopReason"].as_str();
                let key = match stop {
                    Some("refusal") => Some((NOTICE_REFUSAL, "warning")),
                    Some("max_tokens") => Some((NOTICE_MAX_TOKENS, "warning")),
                    Some("max_turn_requests") => Some((NOTICE_MAX_REQUESTS, "warning")),
                    Some("cancelled") => Some((NOTICE_STOPPED, "muted")),
                    _ => None,
                };
                if let Some((key, tone)) = key {
                    let text = ctx.tr(key);
                    notice(&mut state, text, tone);
                }
                done = stop != Some("cancelled");
            }
            Err(error) if error.code == AUTH_REQUIRED && !state.auth.is_empty() => {
                state.phase = Phase::NeedAuth;
                let ran = state.tools.len() > state.turn_tools;
                if !ran {
                    state.items.truncate(before);
                }
                let (text, images, context) = draft;
                let id = state.enqueue(text, images, context);
                state.queue.rotate_right(1);
                if ran || state.stop_sent.is_some() {
                    state.paused = id;
                } else {
                    state.send_now.get_or_insert(id);
                }
                done = true;
            }
            Err(error) if error.code == acp::CLOSED => {}
            Err(error) => {
                let message = describe(ctx, conn, &error);
                let text = ctx.format(ERROR_REQUEST, &[("message", &message)]);
                notice(&mut state, text, "error");
            }
        }
        state.unseen = !ctx.shows(&state);
        state.end_turn(done)
    };
    answer_cancelled(waiting);
    page::touch(ctx, &Dirty::ALL);
    review::refresh(ctx);
    if open {
        send_next(ctx);
    }
}

/// Cancels the running turn and aborts any live plugin terminals.
fn cancel_turn(ctx: &Ctx) {
    let (conn, session, waiting) = {
        let mut state = ctx.lock();
        if !state.busy() {
            return;
        }
        (
            state.connection.clone(),
            state.session.clone(),
            state.take_waiting(None),
        )
    };
    answer_cancelled(waiting);
    terminals::kill_all(ctx);
    page::touch(ctx, &[Dirty::Chat, Dirty::Status, Dirty::Actions]);
    if let (Some(conn), Some(session)) = (conn, session) {
        conn.notify("session/cancel", json!({"sessionId": session}));
    }
}

/// Ends the running turn and pauses the queued messages. Clicking Stop a second time, or waiting
/// [`STOP_WAIT`] without the agent ending the turn, restarts the stuck agent automatically.
pub fn stop(ctx: &Ctx) {
    let (force, watch) = {
        let mut state = ctx.lock();
        if !state.prompting {
            drop(state);
            cancel_turn(ctx);
            return;
        }
        state.send_now = None;
        state.paused = state.next_id;
        match state.stop_sent {
            Some(first) if first.elapsed() >= STOP_FORCE_DEBOUNCE => {
                let text = ctx.tr(NOTICE_STOPPED);
                notice(&mut state, text, "warning");
                (true, None)
            }
            Some(_) => (false, None),
            None => {
                let started = Instant::now();
                state.stop_sent = Some(started);
                (false, Some((state.generation, started)))
            }
        }
    };
    if force {
        restart(ctx);
        return;
    }
    cancel_turn(ctx);
    if let Some((generation, started)) = watch {
        let ctx = ctx.clone();
        thread::spawn(move || {
            thread::sleep(STOP_WAIT);
            let stuck = {
                let mut state = ctx.lock();
                let still_stuck = state.generation == generation
                    && state.prompting
                    && state.stop_sent == Some(started);
                if still_stuck {
                    let text = ctx.tr(NOTICE_STOPPED);
                    notice(&mut state, text, "warning");
                }
                still_stuck
            };
            if stuck {
                restart(&ctx);
            }
        });
    }
}

/// Handles a message of the agent. `conn` is checked against the current connection.
fn incoming(ctx: &Ctx, generation: u64, conn: &Arc<Connection>, message: Incoming) {
    match message {
        Incoming::Closed => closed(ctx, generation, conn),
        Incoming::Notification { method, params } => {
            if method == "session/update" {
                update(ctx, generation, &params);
            } else if method == "$/cancel_request" {
                permission::withdraw(ctx, generation, &params["requestId"]);
                ask::withdraw(ctx, generation, &params["requestId"]);
            }
        }
        Incoming::Request { id, method, params } => {
            if !current(ctx, generation) {
                conn.respond(&id, Err(AcpError::new(acp::INTERNAL, "The session ended.")));
                return;
            }
            // The next message of the agent may withdraw the request.
            let asked = (method == "session/request_permission")
                .then(|| permission::ask(ctx, &id, &params));
            let question = (method == "elicitation/create").then(|| ask::ask(ctx, &id, &params));
            let (ctx, conn) = (ctx.clone(), conn.clone());
            thread::spawn(move || {
                if let Some(question) = question {
                    conn.respond(&id, question.map(|reply| ask::answer(&reply)));
                    return;
                }
                if let Some(asked) = asked {
                    conn.respond(&id, asked.map(|asked| permission::answer(&ctx, &asked)));
                    return;
                }
                let result = match method.as_str() {
                    "fs/read_text_file" => files::read(&ctx, &params),
                    "fs/write_text_file" => files::write(&ctx, &params),
                    "terminal/create" => terminals::create(&ctx, &params),
                    "terminal/output" => terminals::output(&ctx, &params),
                    "terminal/wait_for_exit" => terminals::wait(&ctx, &params),
                    "terminal/kill" => terminals::kill(&ctx, &params),
                    "terminal/release" => terminals::release(&ctx, &params),
                    _ => Err(AcpError::new(METHOD_NOT_FOUND, "Method not found.")),
                };
                conn.respond(&id, result);
                if method == "fs/write_text_file" {
                    review::refresh(&ctx);
                }
            });
        }
    }
}

fn closed(ctx: &Ctx, generation: u64, conn: &Arc<Connection>) {
    let released;
    let waiting = {
        let mut state = ctx.lock();
        let ours = state.generation == generation
            && state
                .connection
                .as_ref()
                .is_some_and(|known| Arc::ptr_eq(known, conn));
        if !ours {
            return;
        }
        state.connection = None;
        state.session = None;
        released = state.retire_terminals();
        if !conn.was_stopped() {
            state.unseen = !ctx.shows(&state);
            state.phase = Phase::Failed(describe(
                ctx,
                conn,
                &AcpError::new(acp::CLOSED, String::new()),
            ));
        }
        let mut waiting = state.end_turn(false);
        waiting.extend(state.lose_subagents());
        waiting
    };
    answer_cancelled(waiting);
    terminals::release_all(ctx, released);
    page::touch(ctx, &Dirty::ALL);
}

fn update(ctx: &Ctx, generation: u64, params: &Value) {
    let mut dirty = Vec::new();
    let mut shown = Vec::new();
    let mut waiting = Vec::new();
    let thinking;
    let mut edits = None;
    let mut titled = false;
    {
        let mut state = ctx.lock();
        if state.generation != generation {
            return;
        }
        let update = acp::update(&params["update"]);
        let owner = state.owner_of(&params["sessionId"]);
        // The commands may arrive before the reply that opens the session has been handled.
        let opening = state.session.is_none() && matches!(state.phase, Phase::Working(_));
        if owner.is_none() && !(opening && matches!(update, acp::Update::Commands(_))) {
            return;
        }
        let owner = owner.flatten();
        let line = page::working_line(&state);
        match update {
            acp::Update::Message { id, text } => {
                // No reply to a prompt ends what the agent writes after a turn.
                if owner.is_none() && !state.prompting && !state.replaying {
                    state.unseen = !ctx.shows(&state);
                }
                let (at, created) = state.add_message(owner, id, &text, false);
                let part = if created {
                    Dirty::Chat
                } else {
                    Dirty::Text(at)
                };
                dirty.extend(state.shown_part(owner, part));
            }
            acp::Update::Image(image) => {
                state.add_image(owner, image, false);
                dirty.extend(state.shown_part(owner, Dirty::Chat));
            }
            acp::Update::Subagent(report) => {
                let (parts, ended) = state.report_subagent(owner, report);
                dirty.extend(parts);
                waiting = ended;
            }
            acp::Update::Directed {
                id,
                sender,
                recipient,
                text,
                more,
            } => {
                if let Some(at) = owner {
                    let sent =
                        sender.is_some_and(|sender| state.owner_of(&json!(sender)) == Some(owner));
                    let parent = state.subagents[at].parent;
                    // What the subagent sends to the session that started it is its answer.
                    if !sent {
                        state.report_message(at, id, &text, more);
                    } else if state.owner_of(&json!(recipient)) == Some(parent) {
                        state.add_message(owner, Some(id), &text, false);
                    }
                    dirty.extend(state.shown_part(owner, Dirty::Chat));
                }
            }
            // The other updates of a subagent have no place on the page.
            acp::Update::UserImage(_)
            | acp::Update::UserMessage { .. }
            | acp::Update::Plan(_)
            | acp::Update::PlanUpdate(_)
            | acp::Update::PlanRemoved(_)
            | acp::Update::Options(_)
            | acp::Update::Commands(_)
            | acp::Update::Usage { .. }
            | acp::Update::Title(_)
            | acp::Update::Notice { .. }
            | acp::Update::Suggestion(_)
            | acp::Update::Mode(_)
                if owner.is_some() => {}
            acp::Update::UserImage(image) => {
                if state.replaying {
                    state.add_image(None, image, true);
                    dirty.push(Dirty::Chat);
                }
            }
            acp::Update::UserMessage { id, text } => {
                if state.replaying {
                    state.add_user_chunk(id, &text);
                    dirty.push(Dirty::Chat);
                }
            }
            acp::Update::Thought { id, text } => {
                let (at, created) = state.add_message(owner, id, &text, true);
                let part = if created {
                    Dirty::Chat
                } else {
                    Dirty::Text(at)
                };
                dirty.extend(state.shown_part(owner, part));
            }
            acp::Update::Tool(report) => {
                // Only a finished call changes files. Permission requests are previews, and a
                // replayed session shows the diffs it once reported but changes nothing now.
                let (at, created) = state.report_tool(owner, report);
                if !state.replaying
                    && state.tools[at].status == "completed"
                    && !state.tools[at].recorded
                {
                    state.tools[at].recorded = true;
                    let diffs: Vec<_> = state.tools[at]
                        .content
                        .iter()
                        .filter_map(|content| match content {
                            acp::Content::Diff { path, old, new } => {
                                Some((path.clone(), old.clone(), new.clone()))
                            }
                            _ => None,
                        })
                        .collect();
                    for (path, old, new) in diffs {
                        if state.record_tool_diff(at, &path, old.as_deref(), &new) {
                            if let Some(file) = state.tracked(&path, old.is_none()) {
                                ctx.chats().reported(&file, state.chat);
                            }
                            dirty.push(Dirty::Review);
                        }
                    }
                }
                if owner.is_none() && sync_todo_plan(&mut state, at) {
                    dirty.push(Dirty::Plan);
                }
                if owner.is_none() && !state.prompting {
                    dirty.extend([Dirty::Status, Dirty::Actions]);
                }
                edits = Some((state.tools[at].id.clone(), state.files_to_keep(at)));
                shown.extend(
                    state.tools[at]
                        .content
                        .iter()
                        .filter_map(|content| match content {
                            acp::Content::Terminal(id) => Some(id.clone()),
                            _ => None,
                        }),
                );
                let part = if created {
                    Dirty::Chat
                } else {
                    Dirty::Tool(at)
                };
                dirty.extend(state.shown_part(owner, part));
            }
            acp::Update::Plan(entries) => {
                set_plan(&mut state, None, entries, None);
                dirty.push(Dirty::Plan);
            }
            acp::Update::PlanUpdate(plan) => {
                let acp::PlanUpdate {
                    id,
                    entries,
                    content,
                } = plan;
                set_plan(&mut state, Some(&id), entries, content);
                dirty.push(Dirty::Plan);
            }
            acp::Update::PlanRemoved(id) => {
                if remove_plan(&mut state, &id) {
                    dirty.push(Dirty::Plan);
                }
            }
            acp::Update::Options(choices) => {
                if !choices.is_empty() {
                    state.choices = choices;
                    dirty.push(Dirty::Actions);
                }
            }
            acp::Update::Commands(commands) => {
                state.commands = commands;
                dirty.extend([Dirty::Commands, Dirty::Status]);
            }
            acp::Update::Usage { used, size } => {
                state.usage = Some((used, size));
                dirty.push(Dirty::Actions);
            }
            acp::Update::Title(title) => {
                state.session_title = Some(history::title_of(&title));
                titled = state.turn > 0;
                dirty.push(Dirty::Status);
            }
            acp::Update::Notice {
                severity,
                title,
                description,
            } => {
                // Notices are live events. A replayed session leaves them out.
                if !state.replaying {
                    let text = if description.is_empty() {
                        title
                    } else {
                        format!("{title}: {description}")
                    };
                    let tone = notice_tone(&severity);
                    notice(&mut state, text, tone);
                    dirty.push(Dirty::Chat);
                }
            }
            acp::Update::Compaction(compaction) => {
                if state.report_compaction(owner, compaction) {
                    dirty.extend(state.shown_part(owner, Dirty::Chat));
                }
            }
            acp::Update::Suggestion(text) => {
                state.suggestion = text;
                dirty.push(Dirty::Commands);
            }
            acp::Update::Mode(mode) => {
                if let Some(choice) = state.choices.iter_mut().find(|c| c.legacy_mode) {
                    choice.current = mode;
                    dirty.push(Dirty::Actions);
                }
            }
            acp::Update::Ignored => {}
        }
        if page::working_line(&state) != line {
            dirty.push(Dirty::Chat);
        }
        thinking = page::animating(ctx, &state);
    }
    answer_cancelled(waiting);
    if titled {
        history::note_title(ctx);
    }
    page::touch(ctx, &dirty);
    if let Some((id, files)) = edits {
        review::keep_texts(ctx, &id, files);
    }
    if thinking {
        start_ticker(ctx);
    }
    for id in shown {
        terminals::refresh_tail(ctx, &id, false);
    }
}

/// Normalizes common todo/plan status labels to the ACP `PlanEntry` vocabulary.
fn normalize_plan_status(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "completed" | "complete" | "done" | "finished" | "closed" => "completed",
        "in_progress" | "in-progress" | "in progress" | "active" | "running" | "working"
        | "started" => "in_progress",
        "cancelled" | "canceled" => "cancelled",
        _ => "pending",
    }
}

/// Parses a JSON array of todo/plan objects into `PlanEntry` values.
fn parse_plan_array(items: &[Value]) -> Vec<acp::PlanEntry> {
    items
        .iter()
        .filter_map(|item| {
            let text = ["content", "title", "text", "subject", "step", "task"]
                .iter()
                .find_map(|k| item[*k].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let status = item["status"]
                .as_str()
                .map(normalize_plan_status)
                .unwrap_or_else(|| {
                    if item["completed"].as_bool() == Some(true)
                        || item["done"].as_bool() == Some(true)
                    {
                        "completed"
                    } else {
                        "pending"
                    }
                });
            Some(acp::PlanEntry {
                text: text.to_owned(),
                status: status.to_owned(),
            })
        })
        .collect()
}

/// Replaces the plan with `id`, where `None` is the legacy single checklist. An empty update,
/// including an empty Markdown document, clears the plan with that id. The updated plan moves to
/// the end of the timeline so that the dock shows the most recent one.
fn set_plan(
    state: &mut State,
    id: Option<&str>,
    entries: Vec<acp::PlanEntry>,
    content: Option<String>,
) {
    let content = content.filter(|text| !text.trim().is_empty());
    if entries.is_empty() && content.is_none() {
        match id {
            Some(id) => {
                remove_plan(state, id);
            }
            None => state
                .items
                .retain(|item| !matches!(item, Item::Plan(plan) if plan.id.is_none())),
        }
        return;
    }
    let plan = Plan {
        id: id.map(str::to_owned),
        entries,
        content,
    };
    match state
        .items
        .iter()
        .position(|item| matches!(item, Item::Plan(shown) if shown.id.as_deref() == id))
    {
        Some(pos) => {
            state.items.remove(pos);
            state.items.push(Item::Plan(plan));
        }
        None => state.items.push(Item::Plan(plan)),
    }
}

fn remove_plan(state: &mut State, id: &str) -> bool {
    let before = state.items.len();
    state
        .items
        .retain(|item| !matches!(item, Item::Plan(plan) if plan.id.as_deref() == Some(id)));
    state.items.len() != before
}

/// Updates `Item::Plan` when a completed `todo` / `TodoWrite` / `update_plan` tool reports tasks,
/// so agents that track plans via tools instead of ACP `sessionUpdate: "plan"` still populate
/// the plan dock above the composer.
fn sync_todo_plan(state: &mut State, at: usize) -> bool {
    let tool = &state.tools[at];
    if tool.status != "completed" {
        return false;
    }
    let name = tool.title.trim().to_ascii_lowercase();
    let base = name.split_whitespace().next().unwrap_or_default();
    if !matches!(
        base,
        "todo" | "todos" | "todowrite" | "todo_write" | "update_plan" | "plan"
    ) {
        return false;
    }
    let Some(raw) = tool
        .input
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
    else {
        return false;
    };
    for key in ["todos", "items", "entries", "tasks", "plan"] {
        if let Some(arr) = raw[key].as_array() {
            let entries = parse_plan_array(arr);
            if !entries.is_empty() || arr.is_empty() {
                set_plan(state, None, entries, None);
                return true;
            }
        }
    }
    let action = raw["action"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if action.is_empty() {
        return false;
    }
    let mut entries = state
        .items
        .iter()
        .find_map(|item| match item {
            Item::Plan(plan) if plan.id.is_none() => Some(plan.entries.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let title = ["title", "content", "text", "subject", "task"]
        .iter()
        .find_map(|k| raw[*k].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let index = raw["id"]
        .as_u64()
        .and_then(|n| usize::try_from(n.checked_sub(1)?).ok())
        .or_else(|| {
            raw["id"]
                .as_str()
                .and_then(|s| s.trim_start_matches('#').parse::<usize>().ok())
                .and_then(|n| n.checked_sub(1))
        })
        .or_else(|| title.and_then(|want| entries.iter().position(|entry| entry.text == want)));
    let changed = match action.as_str() {
        "create" | "add" | "new" => {
            if let Some(text) = title {
                let status = raw["status"]
                    .as_str()
                    .map(normalize_plan_status)
                    .unwrap_or("pending")
                    .to_owned();
                if let Some(existing) = entries.iter_mut().find(|e| e.text == text) {
                    existing.status = status;
                } else {
                    entries.push(acp::PlanEntry {
                        text: text.to_owned(),
                        status,
                    });
                }
                true
            } else {
                false
            }
        }
        "update" | "set" | "edit" | "start" | "begin" | "complete" | "done" | "finish" => {
            let status = match action.as_str() {
                "start" | "begin" => Some("in_progress"),
                "complete" | "done" | "finish" => Some("completed"),
                _ => raw["status"].as_str().map(normalize_plan_status),
            };
            if let Some(at) = index.filter(|&i| i < entries.len()) {
                if let Some(status) = status {
                    entries[at].status = status.to_owned();
                }
                if let Some(text) = title {
                    entries[at].text = text.to_owned();
                }
                true
            } else {
                false
            }
        }
        "delete" | "remove" => {
            if let Some(at) = index.filter(|&i| i < entries.len()) {
                entries.remove(at);
                true
            } else {
                false
            }
        }
        "clear" | "reset" => {
            let had = !entries.is_empty();
            entries.clear();
            had
        }
        _ => false,
    };
    if changed {
        set_plan(state, None, entries, None);
    }
    changed
}

/// Ends the agent when the plugin ends.
pub fn shutdown(state: &Mutex<State>) {
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    let connection = state.connection.take();
    let working = state.working();
    let turn = state.session.take().filter(|_| working);
    drop(state);
    if let Some(connection) = connection {
        connection.end(turn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Tool;

    fn completed_todo(id: &str, input: Value) -> Tool {
        Tool {
            id: id.to_owned(),
            title: "todo".to_owned(),
            target: None,
            kind: "other".to_owned(),
            status: "completed".to_owned(),
            command: None,
            input: Some(input.to_string()),
            content: Vec::new(),
            pics: Vec::new(),
            open: false,
            prompt: None,
            recorded: false,
            before: Default::default(),
            owner: None,
        }
    }

    #[test]
    fn sync_todo_plan_tracks_incremental_and_bulk_todo_tools() {
        let mut state = State::new();
        state.tools.push(completed_todo(
            "t1",
            json!({"action": "create", "title": "Inspect NOTICE"}),
        ));
        assert!(sync_todo_plan(&mut state, 0));
        state.tools.push(completed_todo(
            "t2",
            json!({"action": "create", "title": "Check CPUI"}),
        ));
        assert!(sync_todo_plan(&mut state, 1));
        state.tools.push(completed_todo(
            "t3",
            json!({"action": "update", "id": 1, "status": "completed"}),
        ));
        assert!(sync_todo_plan(&mut state, 2));
        state.tools.push(completed_todo(
            "t4",
            json!({"action": "update", "id": 2, "status": "in_progress"}),
        ));
        assert!(sync_todo_plan(&mut state, 3));

        let plan = state
            .items
            .iter()
            .find_map(|item| match item {
                Item::Plan(plan) => Some(plan.entries.as_slice()),
                _ => None,
            })
            .expect("plan created");
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].text, "Inspect NOTICE");
        assert_eq!(plan[0].status, "completed");
        assert_eq!(plan[1].text, "Check CPUI");
        assert_eq!(plan[1].status, "in_progress");

        state.tools.push(completed_todo(
            "t5",
            json!({"todos": [{"content": "Bulk step", "status": "done"}]}),
        ));
        assert!(sync_todo_plan(&mut state, 4));
        let plan = state
            .items
            .iter()
            .find_map(|item| match item {
                Item::Plan(plan) => Some(plan.entries.as_slice()),
                _ => None,
            })
            .expect("plan updated");
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].text, "Bulk step");
        assert_eq!(plan[0].status, "completed");
    }

    #[test]
    fn identified_plans_replace_and_remove_by_id() {
        let mut state = State::new();
        set_plan(
            &mut state,
            Some("p1"),
            vec![acp::PlanEntry {
                text: "A".into(),
                status: "pending".into(),
            }],
            None,
        );
        set_plan(
            &mut state,
            None,
            vec![acp::PlanEntry {
                text: "todo".into(),
                status: "pending".into(),
            }],
            None,
        );
        let count = |state: &State| {
            state
                .items
                .iter()
                .filter(|i| matches!(i, Item::Plan(_)))
                .count()
        };
        assert_eq!(count(&state), 2);

        set_plan(
            &mut state,
            Some("p1"),
            vec![acp::PlanEntry {
                text: "A".into(),
                status: "completed".into(),
            }],
            None,
        );
        assert_eq!(count(&state), 2);
        let plan = state
            .items
            .iter()
            .find_map(|item| match item {
                Item::Plan(plan) if plan.id.as_deref() == Some("p1") => Some(plan),
                _ => None,
            })
            .expect("identified plan");
        assert_eq!(plan.entries[0].status, "completed");

        set_plan(&mut state, Some("p1"), Vec::new(), Some("# Plan".into()));
        let plan = state
            .items
            .iter()
            .find_map(|item| match item {
                Item::Plan(plan) if plan.id.as_deref() == Some("p1") => Some(plan),
                _ => None,
            })
            .expect("markdown plan");
        assert!(plan.entries.is_empty());
        assert_eq!(plan.content.as_deref(), Some("# Plan"));

        remove_plan(&mut state, "unknown");
        assert_eq!(count(&state), 2);
        remove_plan(&mut state, "p1");
        assert_eq!(count(&state), 1);

        set_plan(&mut state, Some("p1"), Vec::new(), None);
        assert_eq!(count(&state), 1);
    }

    #[test]
    fn identified_plan_order_and_empty_markdown() {
        let mut state = State::new();
        set_plan(
            &mut state,
            Some("p1"),
            vec![acp::PlanEntry {
                text: "A".into(),
                status: "pending".into(),
            }],
            None,
        );
        set_plan(
            &mut state,
            Some("p2"),
            vec![acp::PlanEntry {
                text: "B".into(),
                status: "pending".into(),
            }],
            None,
        );
        assert!(matches!(&state.items[1], Item::Plan(plan) if plan.id.as_deref() == Some("p2")));

        // Updating an older plan moves it to the end, where the dock shows the recent one.
        set_plan(
            &mut state,
            Some("p1"),
            vec![acp::PlanEntry {
                text: "A".into(),
                status: "completed".into(),
            }],
            None,
        );
        assert!(matches!(&state.items[0], Item::Plan(plan) if plan.id.as_deref() == Some("p2")));
        assert!(matches!(&state.items[1], Item::Plan(plan) if plan.id.as_deref() == Some("p1")));

        // An empty Markdown document clears the plan.
        set_plan(&mut state, Some("p1"), Vec::new(), Some("   ".into()));
        assert_eq!(
            state
                .items
                .iter()
                .filter(|item| matches!(item, Item::Plan(_)))
                .count(),
            1
        );
        assert!(!remove_plan(&mut state, "p1"));
        assert!(remove_plan(&mut state, "p2"));
    }
}
