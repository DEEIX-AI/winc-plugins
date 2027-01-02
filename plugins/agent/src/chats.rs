//! The chats of the panel, one for each tab. Each has its own state, agent process and session.
//! The lock of a state may be held while the list of the chats is locked, never the reverse.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use serde_json::{Value, json};
use winc_plugin::Cancel;

use crate::agents;
use crate::attach;
use crate::context;
use crate::history;
use crate::page;
use crate::review;
use crate::session;
use crate::state::{Ctx, Dirty, HistoryEntry, Phase, State, Workspace, answer_cancelled};
use crate::store::{Memory, OpenTab, OpenTabs};
use crate::text::STATUS_WAITING_ITEM;
use crate::winc;

/// The most chats, which is the most tabs that Winc shows in one row of titles.
const MAX_CHATS: usize = 64;

/// What the tab of a chat says about it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Label {
    pub title: Option<String>,
    pub working: bool,
    /// Whether something waits for the user: a request, a finished reply or a failure.
    pub look: bool,
    /// The text of the item in the status bar while a request waits for approval.
    waiting: Option<String>,
    /// The session that the chat holds or is about to open.
    session: Option<String>,
}

struct Chat {
    id: u64,
    state: Arc<Mutex<State>>,
    label: Label,
}

/// A chat that has no changes to review in the file any more.
const NOBODY: u64 = 0;

/// The chats that changed a file and have changes in it to review.
#[derive(Default)]
struct Authors {
    /// Whether an agent reported an edit before any write through Winc.
    disk: bool,
    /// Whether the text that Winc kept holds edits that an agent reported.
    held: bool,
    /// Whether only the reported edits tell all changes of a chat. This stays until no author is
    /// left.
    shared: bool,
    /// Those with edits that their agent reported.
    reported: Vec<u64>,
    /// Those that wrote the file through Winc, the last writer last.
    writers: Vec<u64>,
    /// Whose changes the text that Winc kept does not hold, with [`NOBODY`] for changes that were
    /// kept since.
    newer: Vec<u64>,
}

impl Authors {
    fn add(&mut self, id: u64) {
        let mut authors = self.reported.iter().chain(&self.writers);
        self.shared |= authors.any(|author| *author != id);
        if !self.writers.is_empty() && !self.newer.contains(&id) {
            self.newer.push(id);
        }
    }
}

/// A page that can show the chats.
#[derive(Default)]
pub struct Place {
    pub opened: bool,
    /// The width of its content in pixels, as Winc last told it.
    pub width: Option<f64>,
}

#[derive(Default)]
pub struct Chats {
    list: Vec<Chat>,
    /// The index of the chat that is shown.
    active: usize,
    last_id: u64,
    /// The page in the panel and the one in an editor tab.
    pub places: [Place; 2],
    /// The folders added to the window besides its workspace.
    pub folders: Vec<Workspace>,
    /// The size of the interface font in pixels, when Winc told it.
    pub font: Option<f64>,
    /// Whether the input of the message has the keyboard focus.
    pub typing: bool,
    /// Who changed the files whose changes were neither kept nor rejected.
    authors: HashMap<String, Authors>,
    /// The text of the item in the status bar.
    status: Option<String>,
}

impl Chats {
    fn position(&self, id: u64) -> Option<usize> {
        self.list.iter().position(|chat| chat.id == id)
    }

    fn insert(&mut self, mut state: State) -> u64 {
        self.last_id += 1;
        state.chat = self.last_id;
        self.list.push(Chat {
            id: self.last_id,
            state: Arc::new(Mutex::new(state)),
            label: Label::default(),
        });
        self.last_id
    }

    /// The state of the chat that is shown. The first call makes the first chat.
    pub fn shown(&mut self) -> Arc<Mutex<State>> {
        if self.list.is_empty() {
            self.insert(State::new());
        }
        self.list[self.active].state.clone()
    }

    /// The page that shows the chats.
    pub fn place(&self) -> &Place {
        &self.places[usize::from(winc::in_tab())]
    }

    /// Whether the page shows the chat `id`.
    pub fn shows(&self, id: u64) -> bool {
        self.place().opened && self.list.get(self.active).is_some_and(|chat| chat.id == id)
    }

    /// The labels of all chats and the index of the one that is shown.
    pub fn labels(&self) -> (Vec<&Label>, usize) {
        let labels = self.list.iter().map(|chat| &chat.label).collect();
        (labels, self.active)
    }

    /// Whether a chat has the session `id`.
    pub fn holds(&self, id: &str) -> bool {
        let mut labels = self.list.iter().map(|chat| &chat.label);
        labels.any(|label| label.session.as_deref() == Some(id))
    }

    /// Notes that the agent of the chat reported an edit of the file.
    pub fn reported(&mut self, path: &str, id: u64) {
        let authors = self.authors.entry(path.to_owned()).or_default();
        authors.disk |= authors.writers.is_empty();
        authors.add(id);
        if !authors.reported.contains(&id) {
            authors.reported.push(id);
        }
    }

    /// Notes that the agent of the chat wrote the file through Winc.
    pub fn wrote(&mut self, path: &str, id: u64) {
        // A chat can be closed while Winc writes its file.
        let id = match self.position(id) {
            Some(_) => id,
            None => self.list.get(self.active).map_or(id, |chat| chat.id),
        };
        let authors = self.authors.entry(path.to_owned()).or_default();
        if authors.writers.is_empty() {
            authors.shared |= authors.disk;
            authors.held = !authors.reported.is_empty();
        }
        authors.writers.retain(|writer| *writer != id);
        authors.writers.push(id);
        authors.add(id);
    }

    /// Whether another chat that is open wrote the file last.
    pub fn is_of_other(&self, path: &str, id: u64) -> bool {
        self.authors
            .get(path)
            .and_then(|authors| authors.writers.last())
            .is_some_and(|writer| *writer != id && self.position(*writer).is_some())
    }

    /// Whether only the reported edits of the file tell all changes of a chat, because several
    /// chats changed it or the text that Winc kept is not older than all edits.
    pub fn is_shared(&self, path: &str) -> bool {
        self.authors.get(path).is_some_and(|authors| authors.shared)
    }

    /// Whether the text that Winc kept of the file lacks changes of others than the chat.
    pub fn lacks_others(&self, path: &str, id: u64) -> bool {
        let authors = self.authors.get(path);
        authors.is_some_and(|authors| authors.newer.iter().any(|author| *author != id))
    }

    /// Whether another chat has changes in the file that only the text that Winc kept tells.
    pub fn is_needed(&self, path: &str, id: u64) -> bool {
        self.authors.get(path).is_some_and(|authors| {
            let mut others = authors.writers.iter().filter(|writer| **writer != id);
            others.any(|writer| !authors.reported.contains(writer))
        })
    }

    /// Notes that Winc dropped the text that it kept of the file.
    pub fn dropped(&mut self, path: &str) {
        if let Some(authors) = self.authors.get_mut(path) {
            authors.writers.clear();
            authors.newer.clear();
        }
    }

    /// Takes the chat out of the authors of the file once its changes are kept or rejected. The
    /// value tells whether the text that Winc kept is of no more use.
    pub fn settled(&mut self, path: &str, id: u64, rejected: bool) -> bool {
        let Some(authors) = self.authors.get_mut(path) else {
            return true;
        };
        authors.reported.retain(|author| *author != id);
        authors.writers.retain(|author| *author != id);
        if rejected {
            authors.newer.retain(|author| *author != id);
            // The text that Winc kept would bring the rejected edits back.
            if authors.held {
                authors.newer.push(NOBODY);
            }
        } else if let Some(author) = authors.newer.iter_mut().find(|author| **author == id) {
            *author = NOBODY;
        }
        let unused = authors.writers.is_empty();
        if unused {
            authors.newer.clear();
        }
        if unused && authors.reported.is_empty() {
            self.authors.remove(path);
        }
        unused
    }

    /// Makes the chat `to` the author of what the chat `from` changed.
    fn hand_over(&mut self, from: u64, to: u64) {
        for authors in self.authors.values_mut() {
            let ours = |id: &u64| *id == from || *id == to;
            let silent = |id: &u64| ours(id) && !authors.reported.contains(id);
            let mut all = (authors.reported.iter())
                .chain(&authors.writers)
                .chain(&authors.newer);
            // The text that Winc kept tells the changes of both, also those not reported.
            if !authors.held && authors.writers.iter().any(silent) && all.all(ours) {
                authors.shared = false;
            }
        }
        let lists = self.authors.values_mut().flat_map(|authors| {
            [
                &mut authors.reported,
                &mut authors.writers,
                &mut authors.newer,
            ]
        });
        for ids in lists {
            if let Some(at) = ids.iter().position(|id| *id == from) {
                if ids.contains(&to) {
                    ids.remove(at);
                } else {
                    ids[at] = to;
                }
            }
        }
    }
}

/// All chats, the first tab first.
pub fn all(ctx: &Ctx) -> Vec<Ctx> {
    let chats = ctx.chats();
    let states = chats.list.iter().map(|chat| chat.state.clone());
    states.map(|state| ctx.with(state)).collect()
}

/// The session that the chat holds or is about to open.
fn held(state: &State) -> Option<&String> {
    let resuming = state.resume.as_ref().map(|entry| &entry.id);
    state.session.as_ref().or(resuming)
}

/// The index of the chat with the session `id`.
pub fn holder(ctx: &Ctx, id: &str) -> Option<usize> {
    let mut chats = all(ctx).into_iter();
    chats.position(|chat| held(&chat.lock()).is_some_and(|held| held == id))
}

/// Brings the tab of the chat and the status bar up to date.
pub fn publish(ctx: &Ctx) {
    let (id, label) = {
        let state = ctx.lock();
        let waiting = state.waiting();
        let stuck = matches!(state.phase, Phase::NeedAuth | Phase::Failed(_));
        let label = Label {
            title: page::shown_title(&state).map(str::to_owned),
            working: state.working() || matches!(state.phase, Phase::Working(_)),
            look: waiting.is_some() || stuck || (state.unseen && !state.prompting),
            waiting: waiting.map(|waiting| {
                let agent = crate::agents::find(&state.agents, &state.provider);
                let status = ctx.tr(waiting);
                ctx.format(
                    STATUS_WAITING_ITEM,
                    &[("agent", &agent.name), ("status", &status)],
                )
            }),
            session: held(&state).cloned(),
        };
        (state.chat, label)
    };
    let shown = {
        let mut chats = ctx.chats();
        let Some(at) = chats.position(id) else {
            return;
        };
        let changed = chats.list[at].label != label;
        chats.list[at].label = label;
        (changed && chats.list.len() > 1).then(|| chats.shown())
    };
    show_status(ctx);
    if let Some(state) = shown {
        page::touch(&ctx.with(state), &[Dirty::Status]);
    }
}

/// Shows an item in the status bar while a chat waits for approval.
fn show_status(ctx: &Ctx) {
    let mut chats = ctx.chats();
    let text = chats
        .list
        .iter()
        .find_map(|chat| chat.label.waiting.clone());
    if chats.status != text {
        winc::set_status(&ctx.host, "approval", text.as_deref());
        chats.status = text;
    }
}

/// Draws the chat that is shown now, with the texts that were being written in it.
fn draw(ctx: &Ctx) {
    let inputs = {
        let mut state = ctx.lock();
        state.unseen = false;
        let mut inputs = vec![(page::INPUT, state.input.clone())];
        if state.picking {
            inputs.push((page::FILTER, state.filter.clone()));
        }
        if let Some(custom) = state.custom_draft.clone() {
            inputs.extend([
                (page::CUSTOM_NAME, custom.name),
                (page::CUSTOM_COMMAND, custom.command),
                (page::CUSTOM_ARGS, custom.args),
                (page::CUSTOM_ENV, custom.env),
            ]);
        }
        inputs
    };
    page::render(ctx);
    for (id, text) in inputs {
        winc::set_input(&ctx.host, id, &text);
    }
    page::focus_input(ctx);
    publish(ctx);
    // The other chats may have changed files that this one lists.
    let ctx = ctx.clone();
    thread::spawn(move || review::refresh(&ctx));
}

/// Shows the chat at the index `at` of the tabs.
pub fn show(ctx: &Ctx, at: usize) {
    let state = {
        let mut chats = ctx.chats();
        if at >= chats.list.len() || at == chats.active {
            return;
        }
        chats.active = at;
        chats.shown()
    };
    let ctx = ctx.with(state);
    wake(&ctx);
    draw(&ctx);
    save_open_tabs(&ctx);
}

/// Starts the agent of a restored tab when it is shown for the first time.
fn wake(ctx: &Ctx) {
    let asleep = {
        let state = ctx.lock();
        state.phase == Phase::Idle && state.resume.is_some()
    };
    if asleep {
        session::connect(ctx);
    }
}

/// Collects non-empty tabs from `states` and writes them to `Memory` when changed.
fn persist_tabs(states: &[Arc<Mutex<State>>], active_index: usize) {
    let mut workspace_key: Option<String> = None;
    let mut tabs: Vec<OpenTab> = Vec::new();
    let mut active: usize = 0;
    for (idx, arc) in states.iter().enumerate() {
        let s = arc.lock().unwrap_or_else(PoisonError::into_inner);
        if workspace_key.is_none() {
            workspace_key = s.workspace.as_ref().map(|ws| ws.key());
        }
        let session = s
            .session
            .as_ref()
            .or_else(|| s.resume.as_ref().map(|entry| &entry.id));
        let title = page::chat_title(&s)
            .or_else(|| s.resume.as_ref().map(|entry| entry.title.as_str()))
            .unwrap_or_default()
            .trim()
            .to_owned();
        let has_content = !page::unused(&s) || s.resume.is_some() || !title.is_empty();
        if let Some(session) = session
            && !session.is_empty()
            && has_content
        {
            if idx == active_index {
                active = tabs.len();
            }
            tabs.push(OpenTab {
                agent: s.provider.clone(),
                session: session.clone(),
                title,
            });
        }
    }
    let Some(workspace) = workspace_key else {
        return;
    };
    let open = OpenTabs {
        active: active.min(tabs.len().saturating_sub(1)),
        tabs,
    };
    let mut memory = Memory::load().unwrap_or_default();
    if memory.open_tabs.get(&workspace) == Some(&open)
        || (open.tabs.is_empty() && !memory.open_tabs.contains_key(&workspace))
    {
        return;
    }
    memory.update(|stored| stored.set_open_tabs(&workspace, open));
}

/// Persists the currently open tabs for the active workspace so they can be restored on restart.
pub fn save_open_tabs(ctx: &Ctx) {
    let (states, active) = {
        let chats = ctx.chats();
        let states: Vec<Arc<Mutex<State>>> =
            chats.list.iter().map(|chat| chat.state.clone()).collect();
        (states, chats.active)
    };
    persist_tabs(&states, active);
}

/// Restores previously open tabs for the current workspace. Connects the active tab immediately
/// and leaves inactive tabs ready for lazy connection when clicked. Returns `true` when at least
/// one saved tab was restored.
pub fn restore_open_tabs(ctx: &Ctx) -> bool {
    let (workspace_key, base) = {
        let mut state = ctx.lock();
        if let Some(stored) = Memory::load() {
            state.memory = stored;
        }
        let Some(ws) = state.workspace.as_ref().map(|ws| ws.key()) else {
            return false;
        };
        (ws, state.beside())
    };
    let saved = {
        let state = ctx.lock();
        let Some(entry) = state.memory.open_tabs.get(&workspace_key) else {
            return false;
        };
        if entry.tabs.is_empty() {
            return false;
        }
        entry.clone()
    };

    let only_one_empty = {
        let chats = ctx.chats();
        chats.list.len() <= 1
    } && page::unused(&ctx.lock());
    if !only_one_empty {
        return false;
    }

    let first = &saved.tabs[0];
    let label = |state: &State, tab: &OpenTab| {
        let name = state.memory.name(&tab.agent, &tab.session);
        let title = name.unwrap_or(&tab.title);
        (!title.is_empty()).then(|| title.to_owned())
    };
    {
        let mut state = ctx.lock();
        state.provider = first.agent.clone();
        state.resume = Some(HistoryEntry {
            id: first.session.clone(),
            title: first.title.clone(),
            time: None,
            folder: None,
        });
        state.auto_resume = true;
        state.session_title = (!first.title.is_empty()).then(|| first.title.clone());
    }

    let active_state = {
        let mut chats = ctx.chats();
        if let Some(first_chat) = chats.list.first_mut() {
            first_chat.label.title = label(&base, first);
        }
        for tab in saved.tabs.iter().skip(1) {
            if chats.list.len() >= MAX_CHATS {
                break;
            }
            let mut extra = base.beside();
            extra.provider = tab.agent.clone();
            extra.resume = Some(HistoryEntry {
                id: tab.session.clone(),
                title: tab.title.clone(),
                time: None,
                folder: None,
            });
            extra.auto_resume = true;
            extra.session_title = (!tab.title.is_empty()).then(|| tab.title.clone());
            chats.insert(extra);
            if let Some(inserted) = chats.list.last_mut() {
                inserted.label.title = label(&base, tab);
            }
        }
        chats.active = saved.active.min(chats.list.len().saturating_sub(1));
        chats.shown()
    };

    let active_ctx = ctx.with(active_state);
    session::connect(&active_ctx);
    draw(&active_ctx);
    true
}

/// Opens another chat in a new tab, with the agent `provider` or that of this chat. With `entry`
/// it continues that past session.
fn open(ctx: &Ctx, provider: Option<&str>, entry: Option<HistoryEntry>) {
    let mut state = ctx.lock().beside();
    if let Some(stored) = Memory::load() {
        state.memory = stored;
    }
    if let Some(id) = provider {
        id.clone_into(&mut state.provider);
    }
    state.fresh = provider.is_none() && entry.is_none();
    state.resume = entry;
    let state = {
        let mut chats = ctx.chats();
        if chats.list.len() >= MAX_CHATS {
            return;
        }
        chats.insert(state);
        chats.active = chats.list.len() - 1;
        chats.shown()
    };
    let ctx = ctx.with(state);
    session::connect(&ctx);
    draw(&ctx);
}

/// Whether the chat holds nothing yet, so that another agent or a past chat may take its place.
fn free(ctx: &Ctx) -> bool {
    page::unused(&ctx.lock())
}

/// Opens a new chat beside this one. A chat that is still empty stays.
pub fn new(ctx: &Ctx) {
    if free(ctx) {
        session::close_view(ctx);
    } else {
        leave_views(ctx);
        open(ctx, None, None);
    }
}

/// Closes the views that cover the chat without drawing it.
fn leave_views(ctx: &Ctx) {
    session::clear_overlays(&mut ctx.lock());
}

/// Switches an empty chat to the agent `id`. Another agent gets a new chat otherwise. The agent
/// continues its last chat of the folder, or shows its tab, unless the user asked for a new one.
/// The entry that adds a custom agent shows the setup view.
pub fn pick_agent(ctx: &Ctx, id: &str) {
    if id == agents::CUSTOM_NEW {
        session::edit_custom(ctx, None);
        return;
    }
    let (known, last) = {
        let mut state = ctx.lock();
        if let Some(stored) = Memory::load() {
            state.memory = stored;
        }
        let known = state.provider == id || !state.agents.iter().any(|agent| agent.id == id);
        let fresh = known || state.fresh && page::unused(&state);
        (
            known,
            (!fresh)
                .then(|| history::last_session(&state, id))
                .flatten(),
        )
    };
    if let Some(at) = last.as_ref().and_then(|last| holder(ctx, &last.id)) {
        leave_views(ctx);
        show(ctx, at);
    } else if known || free(ctx) {
        session::pick_agent(ctx, id, last);
    } else {
        leave_views(ctx);
        open(ctx, Some(id), last);
    }
}

/// Opens `folder` in Winc with the past chat `entry` beside the chats that were open there. Chats at
/// work here go on, because the folder then opens in a new window.
fn open_elsewhere(ctx: &Ctx, folder: &str, entry: &HistoryEntry) {
    let busy = all(ctx)
        .iter()
        .any(|chat| chat.lock().needs_close_confirm());
    let (place, key, before, message) = {
        let mut state = ctx.lock();
        let Some(here) = &state.workspace else {
            return;
        };
        let place = here.place(folder);
        let there = Workspace {
            path: folder.to_owned(),
            host: here.host.clone(),
        };
        let key = there.key();
        let tab = OpenTab {
            agent: state.provider.clone(),
            session: entry.id.clone(),
            title: history::title_of(&entry.title),
        };
        let message = json!({
            "folder": there.path,
            "host": there.host,
            "agent": tab.agent,
            "session": tab.session,
            "title": tab.title,
        });
        let mut before = None;
        state.memory.update(|memory| {
            let mut open = memory.open_tabs.get(&key).cloned().unwrap_or_default();
            before = Some(open.clone());
            open.tabs.retain(|known| known.session != tab.session);
            open.tabs.truncate(MAX_CHATS - 1);
            open.active = open.tabs.len();
            open.tabs.push(tab);
            memory.set_open_tabs(&key, open);
        });
        (place, key, before.unwrap_or_default(), message)
    };
    match winc::open_folder(&ctx.host, &Cancel::default(), place, busy) {
        Ok(()) => {
            // The folder can be open in another window already.
            (ctx.host).notify(
                "winc/postMessage",
                json!({"message": {"openChat": message}}),
            );
            session::close_view(ctx);
        }
        Err(error) => {
            let mut state = ctx.lock();
            (state.memory).update(|memory| memory.set_open_tabs(&key, before));
            drop(state);
            winc::notify(&ctx.host, &error.message, true);
        }
    }
}

/// Opens the past chat that another window chose, when this window shows its folder.
pub fn receive(ctx: &Ctx, message: &Value) {
    let text = |name: &str| message[name].as_str().unwrap_or_default();
    let here = ctx.lock().workspace.as_ref().is_some_and(|workspace| {
        workspace.host.as_deref() == message["host"].as_str()
            && history::other_folder(workspace, text("folder")).is_none()
    });
    let (agent, session) = (text("agent"), text("session"));
    let shown = ctx.chats().places.iter().any(|place| place.opened);
    if !here || !shown || agent.is_empty() || session.is_empty() {
        return;
    }
    let entry = HistoryEntry {
        id: session.to_owned(),
        title: text("title").to_owned(),
        time: None,
        folder: None,
    };
    if let Some(at) = holder(ctx, session) {
        leave_views(ctx);
        show(ctx, at);
        return;
    }
    let ready = {
        let state = ctx.lock();
        state.provider == agent && state.phase == Phase::Ready
    };
    if !free(ctx) {
        leave_views(ctx);
        open(ctx, Some(agent), Some(entry));
    } else if ready {
        leave_views(ctx);
        history::open(ctx, entry);
    } else {
        session::pick_agent(ctx, agent, Some(entry));
    }
}

/// Opens the past chat at `index` of the history view: in its folder when that is another one, in its
/// tab when it is open, else in this chat when that is empty, else in a new one. An agent that cannot
/// open chats shows the first message.
pub fn open_history(ctx: &Ctx, index: usize) {
    let (entry, own, able) = {
        let state = ctx.lock();
        let Some(entry) = state.history.get(index).cloned() else {
            return;
        };
        let own = state.session.as_deref() == Some(entry.id.as_str());
        (entry, own, state.caps.load || state.caps.resume)
    };
    if own {
        session::close_view(ctx);
        return;
    }
    if let Some(folder) = &entry.folder {
        open_elsewhere(ctx, folder, &entry);
    } else if let Some(at) = holder(ctx, &entry.id) {
        leave_views(ctx);
        show(ctx, at);
    } else if !able || free(ctx) {
        history::choose(ctx, index);
    } else {
        leave_views(ctx);
        open(ctx, None, Some(entry));
    }
}

/// Closes the tab at index `at`: prompts for confirmation if it would drop active work,
/// otherwise closes it immediately without interrupting another active tab.
pub fn close_at(ctx: &Ctx, at: usize) {
    let target = {
        let chats = ctx.chats();
        if chats.list.len() <= 1 {
            return;
        }
        chats.list.get(at).map(|chat| ctx.with(chat.state.clone()))
    };
    let Some(target) = target else {
        return;
    };
    if target.lock().needs_close_confirm() {
        show(ctx, at);
        crate::confirm::close_chat(&target);
    } else {
        close(&target);
    }
}

/// Ends the agent of the only chat and shows the picker in place of the conversation.
fn clear_last(ctx: &Ctx) {
    session::dispose(ctx);
    let waiting = {
        let mut state = ctx.lock();
        attach::clear(&mut state);
        context::clear(&mut state);
        state.input.clear();
        state.session_title = None;
        state.fresh = true;
        session::clear_overlays(&mut state);
        state.reset_chat()
    };
    answer_cancelled(waiting);
    winc::set_input(&ctx.host, page::INPUT, "");
    session::toggle_picker(ctx);
    page::release_images(ctx);
    publish(ctx);
    save_open_tabs(ctx);
}

/// Closes the tab of the chat and ends its agent. The next one is shown.
pub fn close(ctx: &Ctx) {
    let id = ctx.lock().chat;
    if ctx.chats().list.len() == 1 {
        return clear_last(ctx);
    }
    let next = {
        let mut chats = ctx.chats();
        let Some(at) = chats.position(id) else {
            return;
        };
        chats.list.remove(at);
        if chats.active > at || chats.active == chats.list.len() {
            chats.active -= 1;
        }
        let next = chats.list[chats.active].id;
        chats.hand_over(id, next);
        ctx.with(chats.shown())
    };
    // The last chat stays, so nothing asks whether to close it.
    next.lock().confirm = None;
    wake(&next);
    draw(&next);
    discard(ctx);
    // The changes that only this chat knows can still be reviewed.
    let changes = std::mem::take(&mut ctx.lock().changes);
    review::adopt(&next, changes);
    save_open_tabs(&next);
}

/// Ends the agent of a chat that has left the list and lets Winc drop its images.
fn discard(ctx: &Ctx) {
    session::dispose(ctx);
    let waiting = {
        let mut state = ctx.lock();
        attach::clear(&mut state);
        state.reset_chat()
    };
    answer_cancelled(waiting);
    page::release_images(ctx);
}

/// Closes all chats but this one.
pub fn close_others(ctx: &Ctx) {
    let id = ctx.lock().chat;
    let gone: Vec<Chat> = {
        let mut chats = ctx.chats();
        let (kept, gone) = std::mem::take(&mut chats.list)
            .into_iter()
            .partition(|chat| chat.id == id);
        chats.list = kept;
        chats.active = 0;
        chats.authors.clear();
        gone
    };
    for chat in gone {
        discard(&ctx.with(chat.state));
    }
}

/// Ends all agents when the plugin ends.
pub fn shutdown(chats: &Mutex<Chats>) {
    let (states, active, list) = {
        let mut chats = chats.lock().unwrap_or_else(PoisonError::into_inner);
        let active = chats.active;
        let list = std::mem::take(&mut chats.list);
        let states: Vec<Arc<Mutex<State>>> = list.iter().map(|chat| chat.state.clone()).collect();
        (states, active, list)
    };
    persist_tabs(&states, active);
    thread::scope(|scope| {
        for chat in &list {
            scope.spawn(|| session::shutdown(&chat.state));
        }
    });
}
