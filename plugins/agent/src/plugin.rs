//! Winc events: page lifecycle, settings, terminal exits, the controls and the buttons.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use serde_json::Value;
use winc_plugin::{Call, Fault, Handler, Host, Reply};

use crate::agents::{self, DEFAULT_AGENT};
use crate::chats::{Chats, Place};
use crate::state::{Ctx, Dirty, Item, Phase, Settings, Workspace, answer_cancelled};
use crate::store::Memory;
use crate::{
    actions, ask, attach, chats, confirm, context, history, mcp, page, permission, picker, review,
    session, slash, subagents, terminals, winc,
};

#[derive(Default)]
pub struct Agent {
    chats: Arc<Mutex<Chats>>,
}

impl Agent {
    /// The chat that is shown. The events of the page belong to it.
    fn ctx(&self, host: &Host) -> Ctx {
        let mut chats = self.chats.lock().unwrap_or_else(PoisonError::into_inner);
        Ctx {
            host: host.clone(),
            state: chats.shown(),
            chats: self.chats.clone(),
        }
    }
}

/// The folder of a `winc/initialize` or `winc/workspaceChanged` place, on this machine or on an
/// SSH host.
fn folder(place: &Value) -> Option<Workspace> {
    if let (Some(host), Some(path)) = (
        place["remote"]["host"].as_str(),
        place["remote"]["path"].as_str(),
    ) {
        return Some(Workspace {
            path: path.to_owned(),
            host: Some(host.to_owned()),
        });
    }
    place["path"].as_str().map(Workspace::local)
}

/// The folders added to the window in `winc/initialize` or `winc/foldersChanged`.
fn folders(params: &Value) -> Vec<Workspace> {
    let list = params["folders"].as_array();
    list.into_iter().flatten().filter_map(folder).collect()
}

/// The size of the interface font in an appearance. Older versions of Winc leave it out.
fn font_size(appearance: &Value) -> Option<f64> {
    let size = appearance["uiFont"]["size"].as_f64();
    size.filter(|size| *size > 0.0)
}

/// The numbers after `prefix` in a node id, separated by colons.
fn numbers(id: &str, prefix: &str) -> Option<Vec<usize>> {
    id.strip_prefix(prefix)?
        .split(':')
        .map(|part| part.parse().ok())
        .collect()
}

fn run(ctx: &Ctx, task: impl FnOnce(&Ctx) + Send + 'static) {
    let ctx = ctx.clone();
    thread::spawn(move || task(&ctx));
}

impl Handler for Agent {
    fn notify(&self, host: &Host, method: &str, params: Value) {
        let ctx = self.ctx(host);
        match method {
            "winc/foldersChanged" => ctx.chats().folders = folders(&params),
            "winc/initialize" => {
                {
                    let mut chats = ctx.chats();
                    chats.folders = folders(&params);
                    chats.font = font_size(&params["appearance"]);
                }
                let memory = Memory::load().unwrap_or_default();
                let list = agents::with_customs(&ctx, agents::load_list(), &memory);
                let mut state = ctx.lock();
                state.settings = Settings::read(&params["settings"]);
                state.workspace = folder(&params["workspace"]);
                state.provider = memory
                    .provider
                    .clone()
                    .filter(|id| list.iter().any(|agent| agent.id == *id))
                    .unwrap_or_else(|| DEFAULT_AGENT.to_owned());
                state.agents = list;
                state.memory = memory;
            }
            "winc/settingsChanged" => {
                let settings = Settings::read(&params["settings"]);
                for chat in chats::all(&ctx) {
                    let mut state = chat.lock();
                    let concise = std::mem::replace(&mut state.settings.concise, settings.concise);
                    let changed = state.settings != settings;
                    state.settings = settings.clone();
                    // The agent reads its key when it starts. A past chat that loads goes on.
                    let starting =
                        matches!(state.phase, Phase::Working(_)) && state.session.is_none();
                    let stuck = matches!(state.phase, Phase::NeedAuth | Phase::Failed(_));
                    drop(state);
                    if changed && (starting || stuck) {
                        run(&chat, session::restart);
                    }
                    if concise != settings.concise {
                        page::touch(&chat, &[Dirty::Chat]);
                    }
                }
            }
            "winc/workspaceChanged" => {
                let (moved, connected) = {
                    let mut state = ctx.lock();
                    let workspace = folder(&params);
                    let moved = state.workspace != workspace;
                    if moved {
                        state.review_seq += 1;
                        state.changes.clear();
                        if attach::clear(&mut state) | context::clear(&mut state) {
                            winc::set_input(&ctx.host, page::INPUT, &state.input);
                        }
                        state.workspace = workspace;
                        state.link_lost = false;
                        state.resume = None;
                        state.auto_resume = false;
                        state.fresh = false;
                    }
                    (
                        moved,
                        !matches!(state.phase, Phase::Idle | Phase::NeedsInstall),
                    )
                };
                if moved {
                    chats::close_others(&ctx);
                    if connected {
                        session::dispose(&ctx);
                    }
                    let waiting = ctx.lock().reset_chat();
                    answer_cancelled(waiting);
                    let mut restored_tabs = false;
                    if connected {
                        restored_tabs = chats::restore_open_tabs(&ctx);
                        if !restored_tabs {
                            let mut state = ctx.lock();
                            if let Some(stored) = Memory::load() {
                                state.memory = stored;
                            }
                            state.resume = history::last_session(&state, &state.provider);
                            state.auto_resume = state.resume.is_some();
                        }
                    }
                    if !restored_tabs {
                        page::render(&ctx);
                        if connected {
                            session::connect(&ctx);
                        }
                        page::touch(&ctx, &[Dirty::Status, Dirty::Review, Dirty::Attachments]);
                    }
                    run(&ctx, review::refresh);
                }
            }
            "winc/pageOpened" => {
                let tab = params["page"] == winc::TAB;
                let alone = {
                    let mut chats = ctx.chats();
                    chats.places[usize::from(tab)] = Place {
                        opened: true,
                        width: params["width"].as_f64(),
                    };
                    !chats.places[usize::from(!tab)].opened
                };
                if !alone {
                    return page::show_in(&ctx, true);
                }
                winc::set_in_tab(tab);
                let (chosen, try_restore) = {
                    let mut state = ctx.lock();
                    state.unseen = false;
                    // After the last chat was closed the picker waits for the user.
                    let closed = state.fresh && state.phase == Phase::Idle;
                    let chosen = state.memory.provider.is_some() && !closed;
                    state.picking |= !chosen;
                    let try_restore = chosen
                        && state.phase == Phase::Idle
                        && page::unused(&state)
                        && state.resume.is_none();
                    (chosen, try_restore)
                };
                let restored_tabs = try_restore && chats::restore_open_tabs(&ctx);
                if !restored_tabs {
                    if try_restore {
                        let mut state = ctx.lock();
                        if let Some(stored) = Memory::load() {
                            state.memory = stored;
                        }
                        state.resume = history::last_session(&state, &state.provider);
                        state.auto_resume = state.resume.is_some();
                    }
                    if chosen {
                        session::connect(&ctx);
                    }
                    page::render(&ctx);
                }
                run(&ctx, review::refresh);
                run(&ctx, agents::refresh);
            }
            "winc/message" if params["message"]["openChat"].is_object() => {
                run(&ctx, move |ctx| {
                    chats::receive(ctx, &params["message"]["openChat"]);
                });
            }
            "winc/pageResized" => {
                let tab = params["page"] == winc::TAB;
                ctx.chats().places[usize::from(tab)].width = params["width"].as_f64();
                page::fit(&ctx);
            }
            "winc/appearanceChanged" => {
                let font = font_size(&params);
                if std::mem::replace(&mut ctx.chats().font, font) != font {
                    page::fit(&ctx);
                }
            }
            "winc/focused" if params["page"] == winc::page() => {
                ctx.chats().typing = params["id"] == page::INPUT;
            }
            "winc/pageClosed" => {
                let tab = params["page"] == winc::TAB;
                ctx.chats().places[usize::from(tab)].opened = false;
                if tab == winc::in_tab() {
                    page::show_in(&ctx, !tab);
                }
            }
            "winc/connectionChanged" => {
                let host = params["host"].as_str().unwrap_or_default().to_owned();
                let state = params["state"].as_str().unwrap_or_default().to_owned();
                run(&ctx, move |ctx| {
                    for chat in chats::all(ctx) {
                        session::link_changed(&chat, &host, &state);
                    }
                });
            }
            "winc/diffClosed" => {
                if let Some(id) = params["id"].as_str() {
                    for chat in chats::all(&ctx) {
                        chat.lock().open_diffs.retain(|_, open| open != id);
                    }
                }
            }
            "winc/terminalExited" => {
                if let Some(id) = params["id"].as_u64() {
                    for chat in chats::all(&ctx) {
                        run(&chat, move |ctx| terminals::exited(ctx, id));
                    }
                }
            }
            "winc/input" if params["id"] == page::INPUT => {
                let (changed, attached) = {
                    let mut state = ctx.lock();
                    let blank = state.input.is_empty();
                    let recalled = session::recalls(&state);
                    state.input = params["value"].as_str().unwrap_or_default().to_owned();
                    let ghost = state.suggestion.is_some() && blank != state.input.is_empty();
                    let attached = attach::follow(&mut state) | context::follow(&mut state);
                    let moved = std::mem::take(&mut state.slash_at) != 0;
                    let reopened = std::mem::take(&mut state.slash_closed);
                    let changed = moved
                        || reopened
                        || ghost
                        || recalled != session::recalls(&state)
                        || slash::shown(&state) != state.shown_commands;
                    (changed, attached)
                };
                if attached {
                    page::touch(&ctx, &[Dirty::Attachments]);
                }
                if changed {
                    page::touch(&ctx, &[Dirty::Commands]);
                }
            }
            "winc/input" if params["id"] == page::CUSTOM_COMMAND => {
                let changed = {
                    let mut state = ctx.lock();
                    let Some(custom) = &mut state.custom_draft else {
                        return;
                    };
                    let was_empty = custom.command.trim().is_empty();
                    custom.command = params["value"].as_str().unwrap_or_default().to_owned();
                    was_empty != custom.command.trim().is_empty()
                };
                if changed {
                    page::touch(&ctx, &[Dirty::Setup]);
                }
            }
            "winc/input" if params["id"] == page::CUSTOM_ARGS => {
                if let Some(custom) = &mut ctx.lock().custom_draft {
                    custom.args = params["value"].as_str().unwrap_or_default().to_owned();
                }
            }
            "winc/input" if params["id"] == page::CUSTOM_ENV => {
                if let Some(custom) = &mut ctx.lock().custom_draft {
                    custom.env = params["value"].as_str().unwrap_or_default().to_owned();
                }
            }
            "winc/input" if params["id"] == page::CUSTOM_NAME => {
                if let Some(custom) = &mut ctx.lock().custom_draft {
                    custom.name = params["value"].as_str().unwrap_or_default().to_owned();
                }
            }
            "winc/input" | "winc/submit"
                if params["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("askt:")) =>
            {
                let id = params["id"].as_str().unwrap_or_default();
                if let Some([question, field]) = numbers(id, "askt:").as_deref() {
                    let text = params["value"].as_str().unwrap_or_default();
                    ask::typed(&ctx, *question, *field, text);
                    if method == "winc/submit" {
                        ask::send(&ctx, *question);
                    }
                }
            }
            "winc/input" if params["id"] == page::FILTER => {
                {
                    let mut state = ctx.lock();
                    state.filter = params["value"].as_str().unwrap_or_default().to_owned();
                    state.picker_at = 0;
                }
                page::touch(&ctx, &[Dirty::Picker]);
            }
            "winc/key" => {
                let key = params["key"].as_str().unwrap_or_default();
                match params["id"].as_str() {
                    Some(page::INPUT) if key == "tab" && session::take_suggestion(&ctx) => {}
                    Some(page::INPUT)
                        if matches!(key, "up" | "down")
                            && !slash::keys_active(&ctx, &ctx.lock()) =>
                    {
                        session::recall(&ctx, key == "down");
                    }
                    Some(page::INPUT) => slash::key(&ctx, key),
                    Some(page::FILTER) => picker::key(&ctx, key),
                    Some("") if key == "escape" => run(&ctx, session::escape),
                    _ => {}
                }
            }
            "winc/selectionMenu" if params["id"] == page::QUOTE => {
                if let Some(text) = params["text"].as_str() {
                    actions::quote(&ctx, text);
                }
            }
            "winc/paste" if params["id"] == page::INPUT => {
                if let Some(data) = params["data"].as_str() {
                    attach::pasted(&ctx, data.to_owned());
                }
            }
            "winc/drop"
                if params["id"].as_str().is_some_and(|id| {
                    id == page::INPUT || id == page::COMPOSER || id.starts_with(page::CHAT)
                }) =>
            {
                // The files and the folders of each machine, with `None` for this one.
                let mut hosts: BTreeMap<Option<String>, [Vec<String>; 2]> = BTreeMap::new();
                for (kind, local, remote) in
                    [(0, "paths", "remote"), (1, "folders", "remoteFolders")]
                {
                    for path in params[local].as_array().into_iter().flatten() {
                        if let Some(path) = path.as_str() {
                            hosts.entry(None).or_default()[kind].push(path.into());
                        }
                    }
                    for item in params[remote].as_array().into_iter().flatten() {
                        if let (Some(host), Some(path)) =
                            (item["host"].as_str(), item["path"].as_str())
                        {
                            let host = Some(host.to_owned());
                            hosts.entry(host).or_default()[kind].push(path.into());
                        }
                    }
                }
                run(&ctx, move |ctx| {
                    for (host, [paths, folders]) in hosts {
                        let path = String::new();
                        attach::dropped(ctx, &Workspace { path, host }, &paths, &folders);
                    }
                });
            }
            "winc/submit" if params["id"] == page::INPUT => {
                let text = params["value"].as_str().unwrap_or_default().to_owned();
                run(&ctx, move |ctx| session::send(ctx, &text));
            }
            "winc/action" if params["action"] == "attach" => {
                let context = params["context"].clone();
                run(&ctx, move |ctx| attach::from_menu(ctx, &context));
            }
            "winc/action" if params["action"] == "add-selection" => {
                run(&ctx, context::add_selection);
            }
            "winc/change" => self.change(&ctx, &params),
            "winc/click" if params["url"].is_string() => {
                actions::open_link(&ctx, params["url"].as_str().unwrap_or_default());
            }
            "winc/click" | "winc/activate" => {
                self.click(&ctx, params["id"].as_str().unwrap_or_default());
            }
            _ => {}
        }
    }

    fn request(&self, _host: &Host, _call: &mut Call) -> Reply {
        Err(Fault::Method.into())
    }

    fn close(&self) {
        chats::shutdown(&self.chats);
    }
}

impl Agent {
    fn change(&self, ctx: &Ctx, params: &Value) {
        let id = params["id"].as_str().unwrap_or_default();
        let value = params["value"].as_u64().map(|n| n as usize);
        if let Some([at]) = numbers(id, "cfg:").as_deref() {
            if let Some(value) = value {
                let at = *at;
                let entry = {
                    let state = ctx.lock();
                    let choice = state.choices.get(at);
                    choice.and_then(|choice| page::bypass_entry(choice, state.bypass))
                };
                run(ctx, move |ctx| {
                    if entry.is_some() {
                        permission::set_bypass(ctx, entry == Some(value));
                    }
                    if entry != Some(value) {
                        session::set_choice(ctx, at, value);
                    }
                });
            }
        } else if id == page::BYPASS {
            if let Some(value) = value {
                run(ctx, move |ctx| permission::set_bypass(ctx, value == 1));
            }
        } else if let Some([at, agents @ ..]) = numbers(id, "mcps:")
            .or_else(|| numbers(id, "mcpa:"))
            .as_deref()
        {
            let (at, agent) = (*at, agents.first().copied());
            let on = params["value"] == true;
            run(ctx, move |ctx| mcp::switch(ctx, at, agent, on));
        } else if id == page::TABS && params["property"] == "selected" {
            if let Some(at) = value {
                run(ctx, move |ctx| chats::show(ctx, at));
            }
        } else if id == page::TABS && params["property"] == "close" {
            if let Some(at) = value {
                run(ctx, move |ctx| chats::close_at(ctx, at));
            }
        } else if id == "plan" && params["property"] == "selected" {
            let open = !params["value"].is_null();
            let mut state = ctx.lock();
            state.plan_open = open;
            if open {
                state.changes_open = false;
            }
            drop(state);
            page::touch(ctx, &[Dirty::Plan]);
        } else if id == "cb" && params["property"] == "selected" {
            let open = !params["value"].is_null();
            let mut state = ctx.lock();
            state.changes_open = open;
            if open {
                state.plan_open = false;
            }
            drop(state);
            page::touch(ctx, &[Dirty::Review]);
            run(ctx, review::refresh);
        } else if id == page::ERROR_DETAILS && params["property"] == "selected" {
            ctx.lock().details_open = !params["value"].is_null();
            page::touch(ctx, &[Dirty::Status]);
        } else if let Some(thought) = id.strip_prefix('t').and_then(|n| n.parse::<u64>().ok())
            && params["property"] == "selected"
        {
            let open = !params["value"].is_null();
            for item in ctx.lock().all_items() {
                if let Item::Thought {
                    id, open: shown, ..
                }
                | Item::Task {
                    id, open: shown, ..
                }
                | Item::Compaction {
                    id, open: shown, ..
                } = item
                    && *id == thought
                {
                    *shown = open;
                }
            }
            page::touch(ctx, &[Dirty::Text(thought)]);
        }
    }

    fn click(&self, ctx: &Ctx, id: &str) {
        match id {
            "send" => {
                let text = ctx.lock().input.clone();
                run(ctx, move |ctx| session::send(ctx, &text));
            }
            "stop" => run(ctx, session::stop),
            "attach" => run(ctx, attach::pick),
            "new" => run(ctx, chats::new),
            "closechat" => run(ctx, confirm::close_chat),
            "subback" => run(ctx, subagents::back),
            "substop" => run(ctx, subagents::stop),
            "historyback" => run(ctx, history::back),
            "confirmyes" => run(ctx, confirm::accept),
            "confirmno" => run(ctx, confirm::dismiss),
            "retry" => run(ctx, session::connect),
            "install" => run(ctx, session::install_and_connect),
            "cancel" => run(ctx, session::cancel_connect),
            "agentbtn" | "chooseagent" => run(ctx, session::toggle_picker),
            "history" => run(ctx, history::toggle),
            "historyall" => run(ctx, history::toggle_all),
            "mcp" => run(ctx, mcp::toggle),
            "mcpcheck" => run(ctx, mcp::check_all),
            "mcpedit" => run(ctx, mcp::edit),
            "mcpconnect" => run(ctx, mcp::reconnect),
            "customsave" => run(ctx, session::save_custom),
            "customcancel" => run(ctx, session::cancel_custom),
            "customremove" => run(ctx, confirm::remove_custom),
            "earlier" => page::show_earlier(ctx),
            "latest" => page::show_latest(ctx),
            "question" => page::show_question(ctx),
            "place" => run(ctx, page::switch_place),
            "here" => run(ctx, |ctx| page::show_in(ctx, !winc::in_tab())),
            "keepall" => run(ctx, |ctx| review::keep(ctx, None)),
            "rejectall" => run(ctx, confirm::reject_all),
            _ => self.card_click(ctx, id),
        }
    }

    fn card_click(&self, ctx: &Ctx, id: &str) {
        let change = |prefix: &str, task: fn(&Ctx, u64)| {
            numbers(id, prefix)
                .and_then(|n| n.first().copied())
                .map(|n| run(ctx, move |ctx| task(ctx, n as u64)))
                .is_some()
        };
        if change("rd:", review::diff)
            || change("rn:", review::diff)
            || change("rk:", |ctx, id| review::keep(ctx, Some(id)))
            || change("rr:", |ctx, id| review::reject(ctx, Some(id)))
        {
            return;
        }
        if let Some([tool, option]) = numbers(id, "perm:").as_deref() {
            let (tool, option) = (*tool, *option);
            run(ctx, move |ctx| actions::choose(ctx, tool, option));
        } else if let Some([tool]) = numbers(id, "tt:").as_deref() {
            let tool = *tool;
            if let Some(known) = ctx.lock().tools.get_mut(tool) {
                known.open = !known.open;
            }
            page::touch(ctx, &[Dirty::Tool(tool)]);
        } else if let Some([subagent]) = numbers(id, "sa:")
            .or_else(|| numbers(id, "sav:"))
            .as_deref()
        {
            let subagent = *subagent;
            run(ctx, move |ctx| subagents::open(ctx, subagent));
        } else if let Some([at]) = numbers(id, "pick:").as_deref() {
            let at = *at;
            run(ctx, move |ctx| session::pick_choice(ctx, at));
        } else if let Some([at, value]) = numbers(id, "speed:").as_deref() {
            let (at, value) = (*at, *value);
            run(ctx, move |ctx| session::set_choice(ctx, at, value));
        } else if let Some([question, field, choice]) = numbers(id, "askp:").as_deref() {
            ask::pick(ctx, *question, *field, *choice);
        } else if let Some([question]) = numbers(id, "asks:").as_deref() {
            ask::send(ctx, *question);
        } else if let Some([question]) = numbers(id, "askx:").as_deref() {
            ask::skip(ctx, *question);
        } else if let Some([queued]) = numbers(id, "qg:").as_deref() {
            let queued = *queued as u64;
            run(ctx, move |ctx| session::steer(ctx, queued));
        } else if let Some([queued]) = numbers(id, "qs:").as_deref() {
            let queued = *queued as u64;
            run(ctx, move |ctx| session::send_now(ctx, queued));
        } else if let Some([image]) = numbers(id, "ar:").as_deref() {
            let image = *image as u64;
            run(ctx, move |ctx| attach::remove(ctx, image));
        } else if let Some([item]) = numbers(id, "cr:").as_deref() {
            let item = *item as u64;
            run(ctx, move |ctx| context::remove(ctx, item));
        } else if let Some([queued]) = numbers(id, "qr:").as_deref() {
            let queued = *queued as u64;
            run(ctx, move |ctx| session::unqueue(ctx, queued));
        } else if let Some([at]) = numbers(id, "hs:").as_deref() {
            let at = *at;
            run(ctx, move |ctx| chats::open_history(ctx, at));
        } else if let Some([at]) = numbers(id, "hr:").as_deref() {
            let at = *at;
            run(ctx, move |ctx| history::rename(ctx, at));
        } else if let Some([at]) = numbers(id, "hd:").as_deref() {
            confirm::delete_chat(ctx, *at);
        } else if let Some(name) = id.strip_prefix("cmd:") {
            let name = name.to_owned();
            run(ctx, move |ctx| slash::pick(ctx, &name));
        } else if let Some(agent) = id.strip_prefix("customedit:") {
            let agent = agent.to_owned();
            run(ctx, move |ctx| session::edit_custom(ctx, Some(&agent)));
        } else if let Some(agent) = id.strip_prefix("pick:") {
            let agent = agent.to_owned();
            run(ctx, move |ctx| chats::pick_agent(ctx, &agent));
        } else if let Some([at]) = numbers(id, "mcpr:").as_deref() {
            mcp::show_details(ctx, *at);
        } else if let Some([message, task]) = numbers(id, "bg:").as_deref() {
            let (message, task) = (*message, *task);
            run(ctx, move |ctx| actions::open_output(ctx, message, task));
        } else if let Some([tool, at]) = numbers(id, "tdiff:").as_deref() {
            let (tool, at) = (*tool, *at);
            run(ctx, move |ctx| actions::tool_diff(ctx, tool, at));
        } else if let Some([tool]) = numbers(id, "tpaste:").as_deref() {
            let tool = *tool;
            run(ctx, move |ctx| actions::paste_command(ctx, tool));
        } else if let Some([at]) = numbers(id, "auth:").as_deref() {
            let at = *at;
            run(ctx, move |ctx| session::authenticate(ctx, at));
        } else if let Some([at]) = numbers(id, "authrun:").as_deref() {
            let at = *at;
            run(ctx, move |ctx| session::run_auth_terminal(ctx, at));
        }
    }
}
