//! The state shared by the event handlers and the threads that talk to the agent.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use serde_json::{Value, json};
use winc_plugin::Host;

use crate::acp::{
    self, AgentCommand, Choice, Connection, Content, Launch, PermissionOption, PlanEntry,
    ToolReport,
};
use crate::agents::{AgentInfo, DEFAULT_AGENT};
use crate::ask::Question;
use crate::chats::Chats;
use crate::pictures::{Pic, Pictures};
use crate::review::{Before, Change};
use crate::store::{Custom, Memory};
pub use crate::subagents::Owner;
use crate::subagents::Subagent;
use crate::text::{STATUS_ANSWER, STATUS_APPROVAL};
use crate::winc::Position;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub anthropic_key_file: String,
    pub openai_key_file: String,
    pub gemini_key_file: String,
    /// Whether the chat leaves out thoughts and tool calls.
    pub concise: bool,
}

impl Settings {
    pub fn read(values: &Value) -> Self {
        let text = |key: &str| values[key].as_str().unwrap_or_default().trim().to_owned();
        Self {
            anthropic_key_file: text("anthropicApiKeyFile"),
            openai_key_file: text("openaiApiKeyFile"),
            gemini_key_file: text("geminiApiKeyFile"),
            concise: values["conciseChat"].as_bool().unwrap_or_default(),
        }
    }
}

/// The folder of the window: on this machine, or on an SSH host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    /// The path of the folder on the machine that holds it.
    pub path: String,
    /// The SSH target as Winc shows it, `None` for a folder on this machine.
    pub host: Option<String>,
}

impl Workspace {
    pub fn local(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            host: None,
        }
    }

    /// The `{path, remote}` fields that name `path` on the machine of the folder.
    pub fn place(&self, path: &str) -> Value {
        match &self.host {
            Some(host) => json!({"path": null, "remote": {"host": host, "path": path}}),
            None => json!({"path": path, "remote": null}),
        }
    }

    /// Whether `path` is an absolute path inside the folder.
    pub fn contains(&self, path: &str) -> bool {
        match self.host {
            Some(_) => remote_inside(&self.path, path),
            None => inside(&self.path, path),
        }
    }

    /// The absolute path that `path` names in the folder.
    pub fn join(&self, path: &str) -> String {
        if self.host.is_none() {
            let joined = Path::new(&self.path).join(path);
            joined.to_string_lossy().into_owned()
        } else if path.starts_with('/') {
            path.to_owned()
        } else {
            format!("{}/{path}", self.path.trim_end_matches('/'))
        }
    }

    /// `path` under the name Winc uses for it, `None` when it is not an absolute path inside the
    /// folder.
    pub fn resolve(&self, path: &str) -> Option<String> {
        match self.host {
            Some(_) => self.contains(path).then(|| path.to_owned()),
            None => workspace_path(&self.path, path)?
                .to_str()
                .map(str::to_owned),
        }
    }

    /// The text that tells folders apart in the saved sessions.
    pub fn key(&self) -> String {
        match &self.host {
            Some(host) => format!("{host}:{}", self.path),
            None => self.path.clone(),
        }
    }
}

/// Whether `path` is an absolute path on a remote host that lies in `root`. Only the text is
/// compared.
pub fn remote_inside(root: &str, path: &str) -> bool {
    let root = root.trim_end_matches('/');
    path.starts_with('/')
        && !path.split('/').any(|part| part == "..")
        && (path == root
            || path
                .strip_prefix(root)
                .is_some_and(|rest| rest.starts_with('/')))
}

/// A past session in the history view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: String,
    pub title: String,
    /// Seconds since the Unix epoch.
    pub time: Option<i64>,
    /// The folder of the session when it is not the open one.
    pub folder: Option<String>,
}

/// How far the connection to the agent has come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// No agent process.
    Idle,
    /// The chosen agent is not installed locally yet and waits for user confirmation.
    NeedsInstall,
    /// Installing or starting the agent. The text says what is going on.
    Working(String),
    /// The agent wants the user to sign in.
    NeedAuth,
    /// A session is open.
    Ready,
    /// The agent could not be started or stopped. The text says why.
    Failed(String),
}

/// What a tool call has produced so far.
pub struct Tool {
    pub id: String,
    /// The session that the call belongs to.
    pub owner: Owner,
    pub title: String,
    pub status: String,
    pub content: Vec<Content>,
    /// The images among the content.
    pub pics: Vec<Pic>,
    pub prompt: Option<Prompt>,
    /// The ACP kind of the tool, such as `edit` or `execute`.
    pub kind: String,
    /// Whether the details of the call are shown.
    pub open: bool,
    /// Whether the diffs of the finished call have been recorded as changes.
    pub recorded: bool,
    /// What was at the paths of the diffs when the call named them, by path. `None` when that
    /// cannot be told apart from the edit of the call.
    pub before: HashMap<String, Option<Before>>,
    /// The raw input of the tool as indented JSON.
    pub input: Option<String>,
    /// The command line among the raw input.
    pub command: Option<String>,
    /// File path, query or URL extracted from ACP `locations` / `rawInput`.
    pub target: Option<String>,
}

/// A permission request that waits for the user.
pub struct Prompt {
    /// The id of the request.
    pub request: Value,
    pub options: Vec<PermissionOption>,
    pub answer: Sender<Option<String>>,
}

/// An entry of the conversation as the page shows it.
pub enum Item {
    User(String),
    Agent {
        id: u64,
        message: Option<String>,
        text: String,
    },
    Thought {
        id: u64,
        message: Option<String>,
        text: String,
        open: bool,
    },
    Tool(usize),
    /// A subagent that the session has started.
    Subagent(usize),
    /// A message that a subagent received from another session.
    Task {
        id: u64,
        message: String,
        text: String,
        open: bool,
    },
    /// The labels of the code that the user added to the message above.
    Context(Vec<String>),
    /// An image in the message of the agent, or one the user attached when `user` is set.
    Image {
        pic: Pic,
        user: bool,
    },
    Plan(Vec<PlanEntry>),
    Notice {
        text: String,
        tone: &'static str,
    },
    /// A context compaction that the agent reported on the timeline.
    Compaction {
        id: u64,
        /// The id that the agent gave the compaction.
        compaction: String,
        /// The status that was reported last: `in_progress`, `completed`, `failed`,
        /// `cancelled`, or another value that the agent chose.
        status: String,
        /// Why the compaction failed.
        error: Option<String>,
        /// The summary that the agent retains, as chunks and `summary` patches build it.
        summary: String,
        /// Whether the summary is shown.
        open: bool,
    },
}

/// An action that waits for the user to confirm it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confirm {
    CloseChat,
    RejectAll,
    /// Forgetting the custom agent in the setup view.
    RemoveCustom,
    /// Deleting the past session with this id.
    DeleteChat(String),
}

/// An image that the user attached to the message being written.
#[derive(Clone)]
pub struct Attachment {
    pub id: u64,
    /// The number that the text of the message names the image by.
    pub number: usize,
    /// Whether Winc has sent a text of the input that names the image.
    pub named: bool,
    pub name: String,
    pub pic: Pic,
    pub mime: &'static str,
    /// Standard base64.
    pub data: String,
}

/// Code that the user added from an editor to the message being written.
#[derive(Clone)]
pub struct ContextItem {
    pub id: u64,
    /// The identifier of the document in Winc.
    pub document: u64,
    /// The file name, or the name of the document when it is not saved.
    pub name: String,
    /// The path on the machine that holds the document, `None` for an unsaved document.
    pub path: Option<String>,
    pub language: String,
    /// The first and the last selected place, in document order.
    pub start: Position,
    pub end: Position,
    pub text: String,
    /// The name with the lines, which no other item of the message has.
    pub label: String,
    /// Whether Winc has sent a text of the input that names the item.
    pub named: bool,
}

/// A message typed during a turn that is not sent yet.
pub struct Queued {
    pub id: u64,
    /// Whether the message is on its way into the running turn.
    pub steering: bool,
    pub text: String,
    pub images: Vec<Attachment>,
    pub context: Vec<ContextItem>,
}

/// A terminal that the agent opened through `terminal/create`.
pub struct Term {
    /// The id the agent knows it by.
    pub id: String,
    /// The id in Winc, `None` once the terminal is released.
    pub winc: Option<u64>,
    pub command: String,
    /// The output limit the agent asked for.
    pub limit: Option<usize>,
    /// The end of the output, as shown on the tool call.
    pub tail: String,
    /// The tail reads started and the last one applied, so that a late read is dropped.
    pub reads: u64,
    pub applied: u64,
}

/// A sign in command that runs in a Winc terminal.
pub struct AuthRun {
    /// The id of the terminal once it is open.
    pub terminal: Option<u64>,
}

/// A part of the page that has to be drawn again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dirty {
    Status,
    Chat,
    Plan,
    /// The area above the composer: plan, confirmation and changes.
    Review,
    Actions,
    /// The save button of the setup view of the custom agent.
    Setup,
    /// The commands listed above the composer.
    Commands,
    /// The images and the code attached to the message being written.
    Attachments,
    /// The agent list of the picker.
    Picker,
    /// The view of the MCP servers.
    Mcp,
    /// The streamed text of an agent message or thought, by its entry id.
    Text(u64),
    Tool(usize),
    /// The row of a subagent, or its bar when its view is shown.
    Subagent(usize),
}

impl Dirty {
    /// The parts that do not belong to one entry of the conversation.
    pub const ALL: [Dirty; 7] = [
        Dirty::Status,
        Dirty::Chat,
        Dirty::Plan,
        Dirty::Review,
        Dirty::Actions,
        Dirty::Commands,
        Dirty::Attachments,
    ];
}

pub struct State {
    pub settings: Settings,
    pub memory: Memory,
    pub workspace: Option<Workspace>,
    /// Whether the SSH connection of the folder is lost or stalled.
    pub link_lost: bool,
    /// The number of the chat among those of the panel.
    pub chat: u64,
    /// Whether the agent finished or failed while the chat was not shown.
    pub unseen: bool,
    /// The past session to continue as soon as the agent is ready.
    pub resume: Option<HistoryEntry>,
    /// Whether `resume` is an automatic startup/workspace restore that should fall back silently.
    pub auto_resume: bool,
    /// Whether the user asked for a new chat here, so that a chosen agent starts one too.
    pub fresh: bool,
    /// The id of the chosen agent.
    pub provider: String,
    /// The agents of the picker.
    pub agents: Vec<AgentInfo>,
    /// Whether the picker replaces the chat and composer.
    pub picking: bool,
    /// The text typed in the filter of the picker.
    pub filter: String,
    /// The highlighted entry of the picker, as an index into the entries that match the filter.
    pub picker_at: usize,
    /// Whether the history view replaces the chat and composer.
    pub history_open: bool,
    /// Whether the history view lists the sessions of every folder.
    pub history_all: bool,
    /// The past sessions of the history view, newest first.
    pub history: Vec<HistoryEntry>,
    /// Whether the view of the MCP servers replaces the chat and composer.
    pub mcp_open: bool,
    /// The server whose details that view shows.
    pub mcp_shown: Option<String>,
    /// The servers that the session was opened with.
    pub mcp_sent: Option<Value>,
    /// Whether the list of past sessions is being read.
    pub history_loading: bool,
    /// The entry of the history view whose first message is shown.
    pub history_detail: Option<usize>,
    /// What the agent can do with past sessions.
    pub caps: acp::Capabilities,
    /// The title of the open session, from its first message.
    pub session_title: Option<String>,
    /// Whether the agent is replaying a stored session.
    pub replaying: bool,
    /// The id of the user message that the replay is adding chunks to.
    pub replay_message: Option<String>,
    /// Whether the working line is being redrawn on a timer.
    pub ticker: bool,
    /// The dots after the word on the working line, 0 to 3.
    pub dots: usize,
    /// Whether the details of a connection error are open.
    pub details_open: bool,
    /// The custom agent in the setup view, with what is typed there. `None` while it is not shown.
    pub custom_draft: Option<Custom>,
    pub plan_open: bool,
    pub changes_open: bool,
    /// What the input box was last drawn with: disabled flag and placeholder.
    pub input_look: String,
    /// The index after the last entry of the part of the chat that is shown. `None` for the
    /// newest part.
    pub shown_end: Option<usize>,
    /// The entry of the question that was shown last.
    pub question: Option<usize>,
    /// The subagents of the chat, in the order they were announced.
    pub subagents: Vec<Subagent>,
    /// The subagent whose view replaces the chat.
    pub viewing: Owner,
    /// Whether the last drawn page had a request that waits for approval.
    pub waiting_shown: bool,
    /// Whether the chat was last drawn without its sentence because the dock has content.
    pub compact_seen: bool,
    /// Whether the chat was last drawn with the centre status/empty view.
    pub center_seen: bool,
    /// Whether the dock was last drawn with queued messages.
    pub queue_seen: bool,
    /// The names of the commands listed above the composer when it was last drawn.
    pub shown_commands: Vec<String>,
    /// The highlighted command of the list above the composer.
    pub slash_at: usize,
    /// Whether Escape closed the list of commands. It opens again when the input changes.
    pub slash_closed: bool,
    pub phase: Phase,
    /// Counts the connections made, so that late results of an old one are dropped.
    pub generation: u64,
    pub connection: Option<Arc<Connection>>,
    pub launch: Option<Launch>,
    pub session: Option<String>,
    pub auth: Vec<acp::AuthMethod>,
    pub choices: Vec<Choice>,
    /// Whether the plugin approves the permission requests of this chat.
    pub bypass: bool,
    /// The tokens in the context of the session and the most it holds.
    pub usage: Option<(u64, u64)>,
    /// The commands the agent offers in the session.
    pub commands: Vec<AgentCommand>,
    pub items: Vec<Item>,
    pub tools: Vec<Tool>,
    pub changes: Vec<Change>,
    /// The diff id of each file with an open comparison tab.
    pub open_diffs: HashMap<PathBuf, String>,
    /// Counts the reads of the change list, so that a late result is dropped.
    pub review_seq: u64,
    pub terminals: Vec<Term>,
    pub auth_run: Option<AuthRun>,
    pub input: String,
    /// Whether the input takes the keyboard focus as soon as it is shown and takes text.
    pub refocus: bool,
    /// The images attached to the message being written.
    pub attachments: Vec<Attachment>,
    /// The images that the text of the message no longer names. They come back with their name.
    pub unnamed: Vec<Attachment>,
    /// The code added to the message being written.
    pub context: Vec<ContextItem>,
    /// The code that the text of the message no longer names. It comes back with its name.
    pub unnamed_context: Vec<ContextItem>,
    /// The images of the chat that Winc holds.
    pub pictures: Pictures,
    pub prompting: bool,
    /// Counts the turns started.
    pub turn: u64,
    /// The index in `tools` of the first tool call of the running turn.
    pub turn_tools: usize,
    /// The questions of the agent that wait for the user.
    pub questions: Vec<Question>,
    /// The message that the agent suggests to send next.
    pub suggestion: Option<String>,
    /// The messages typed during a turn, in the order they are sent.
    pub queue: Vec<Queued>,
    /// The queued message to send as soon as the agent is ready and idle, even when the others
    /// are paused.
    pub send_now: Option<u64>,
    /// The id of the last queued message that waits for the user because a turn was stopped or
    /// failed. The messages before it wait too.
    pub paused: u64,
    /// When the user first stopped the running turn.
    pub stop_sent: Option<Instant>,
    /// The action that waits for a confirmation.
    pub confirm: Option<Confirm>,
    pub next_id: u64,
    pub dirty: Vec<Dirty>,
    pub flushing: bool,
    /// The reply that was sent to the page last and when its next text may follow.
    pub text_due: Option<(u64, Instant)>,
    /// Texts that wait for that time.
    pub late: Vec<Dirty>,
}

impl State {
    pub fn new() -> Self {
        Self {
            settings: Settings::default(),
            memory: Memory::default(),
            workspace: None,
            link_lost: false,
            chat: 0,
            unseen: false,
            resume: None,
            auto_resume: false,
            fresh: false,
            provider: DEFAULT_AGENT.to_owned(),
            agents: Vec::new(),
            picking: false,
            filter: String::new(),
            picker_at: 0,
            history_open: false,
            history_all: false,
            history: Vec::new(),
            mcp_open: false,
            mcp_shown: None,
            mcp_sent: None,
            history_loading: false,
            history_detail: None,
            caps: acp::Capabilities::default(),
            session_title: None,
            replaying: false,
            replay_message: None,
            ticker: false,
            dots: 0,
            details_open: false,
            custom_draft: None,
            plan_open: false,
            changes_open: false,
            input_look: String::new(),
            shown_end: None,
            question: None,
            subagents: Vec::new(),
            viewing: None,
            waiting_shown: false,
            compact_seen: false,
            center_seen: false,
            queue_seen: false,
            shown_commands: Vec::new(),
            slash_at: 0,
            slash_closed: false,
            phase: Phase::Idle,
            generation: 0,
            connection: None,
            launch: None,
            session: None,
            auth: Vec::new(),
            choices: Vec::new(),
            bypass: false,
            usage: None,
            commands: Vec::new(),
            items: Vec::new(),
            tools: Vec::new(),
            changes: Vec::new(),
            open_diffs: HashMap::new(),
            review_seq: 0,
            terminals: Vec::new(),
            auth_run: None,
            input: String::new(),
            refocus: false,
            attachments: Vec::new(),
            unnamed: Vec::new(),
            unnamed_context: Vec::new(),
            context: Vec::new(),
            pictures: Pictures::default(),
            prompting: false,
            turn: 0,
            turn_tools: 0,
            questions: Vec::new(),
            suggestion: None,
            queue: Vec::new(),
            send_now: None,
            paused: 0,
            stop_sent: None,
            confirm: None,
            next_id: 0,
            dirty: Vec::new(),
            flushing: false,
            text_due: None,
            late: Vec::new(),
        }
    }

    /// The state of a new chat with the same agent and folder.
    pub fn beside(&self) -> Self {
        Self {
            settings: self.settings.clone(),
            memory: self.memory.clone(),
            workspace: self.workspace.clone(),
            link_lost: self.link_lost,
            provider: self.provider.clone(),
            agents: self.agents.clone(),
            pictures: self.pictures.beside(),
            ..Self::new()
        }
    }

    /// Marks the terminals of the agent as released. The Winc ids to release are returned.
    pub fn retire_terminals(&mut self) -> Vec<u64> {
        self.terminals
            .iter_mut()
            .filter_map(|term| term.winc.take())
            .collect()
    }

    /// Adds `text` to the last entry when it is part of the same message, else starts one. The
    /// second value tells whether the entry was not visible before, because it is new or blank.
    pub fn add_message(
        &mut self,
        owner: Owner,
        message: Option<String>,
        text: &str,
        thought: bool,
    ) -> (u64, bool) {
        // A message of the user or a notice may arrive while the agent writes.
        let between = |item: &Item| {
            matches!(
                item,
                Item::User(_)
                    | Item::Context(_)
                    | Item::Image { user: true, .. }
                    | Item::Notice { .. }
            )
        };
        let items = self.items_of(owner);
        let last = match message {
            Some(_) => items.iter().rposition(|item| !between(item)),
            None => items.len().checked_sub(1),
        };
        if let Some(last) = last {
            match &mut items[last] {
                Item::Agent {
                    id,
                    message: at,
                    text: shown,
                } if !thought && (message.is_none() || *at == message) => {
                    let blank = shown.trim().is_empty();
                    shown.push_str(text);
                    return (*id, blank);
                }
                Item::Thought {
                    id,
                    message: at,
                    text: shown,
                    ..
                } if thought && (message.is_none() || *at == message) => {
                    let blank = shown.trim().is_empty();
                    shown.push_str(text);
                    return (*id, blank);
                }
                _ => {}
            }
        }
        self.next_id += 1;
        let id = self.next_id;
        let text = text.to_owned();
        self.items_of(owner).push(if thought {
            Item::Thought {
                id,
                message,
                text,
                open: false,
            }
        } else {
            Item::Agent { id, message, text }
        });
        (id, true)
    }

    /// Adds a chunk of a replayed message of the user. A chunk of the same message, or one
    /// without an id that follows a message of the user, continues the last entry.
    pub fn add_user_chunk(&mut self, message: Option<String>, text: &str) {
        let continues = match (&message, &self.replay_message) {
            (Some(id), Some(known)) => id == known,
            (None, _) => true,
            _ => false,
        };
        if !(continues && matches!(self.items.last(), Some(Item::User(_)))) {
            self.replay_message = message;
            self.items.push(Item::User(String::new()));
        }
        if let Some(Item::User(shown)) = self.items.last_mut() {
            shown.push_str(text);
            let kept = crate::history::strip_context(shown).len();
            shown.truncate(kept);
            if shown.is_empty() {
                self.items.pop();
            }
        }
    }

    /// Applies a report of a tool call, adding the call to its session when it is new. The ids
    /// of the calls of a subagent get its index, as two sessions may use the same id.
    pub fn report_tool(&mut self, owner: Owner, mut report: ToolReport) -> (usize, bool) {
        if let Some(at) = owner {
            report.id = format!("{at}/{}", report.id);
        }
        let found = self.tools.iter().position(|tool| tool.id == report.id);
        let at = found.unwrap_or_else(|| {
            self.tools.push(Tool {
                id: report.id.clone(),
                owner,
                title: String::new(),
                status: "pending".to_owned(),
                content: Vec::new(),
                pics: Vec::new(),
                prompt: None,
                kind: String::new(),
                open: false,
                recorded: false,
                before: HashMap::new(),
                input: None,
                command: None,
                target: None,
            });
            self.tools.len() - 1
        });
        if let Some(images) = report.images {
            let pics = images
                .into_iter()
                .map(|image| self.pictures.admit(&image.mime, image.data, image.bytes))
                .collect();
            self.tools[at].pics = pics;
        }
        let tool = &mut self.tools[at];
        if let Some(title) = report.title {
            tool.title = title;
        }
        if let Some(status) = report.status {
            tool.status = status;
        }
        if let Some(kind) = report.kind {
            tool.kind = kind;
        }
        if let Some(content) = report.content {
            let keeps_diff = tool.kind == "edit"
                && tool.status != "failed"
                && tool
                    .content
                    .iter()
                    .any(|item| matches!(item, Content::Diff { .. }))
                && !content
                    .iter()
                    .any(|item| matches!(item, Content::Diff { .. }));
            if keeps_diff {
                tool.content
                    .retain(|item| matches!(item, Content::Diff { .. }));
                tool.content.extend(content);
            } else {
                tool.content = content;
            }
        }
        if report.input.is_some() {
            tool.input = report.input;
        }
        if report.command.is_some() {
            tool.command = report.command;
        }
        if report.target.is_some() {
            tool.target = report.target;
        }
        if found.is_none() {
            self.items_of(owner).push(Item::Tool(at));
        }
        (at, found.is_none())
    }

    /// Forgets the conversation. The message being written stays, with what is attached to it.
    /// The waiting requests are returned to be answered.
    pub fn reset_chat(&mut self) -> Vec<Sender<Option<String>>> {
        let mut waiting = self.end_turn(false);
        waiting.extend(self.lose_subagents());
        self.shown_end = None;
        self.question = None;
        self.viewing = None;
        self.bypass = false;
        self.usage = None;
        self.items.clear();
        self.subagents.clear();
        self.tools.clear();
        self.terminals.clear();
        self.suggestion = None;
        self.queue.clear();
        self.send_now = None;
        self.paused = 0;
        self.confirm = None;
        self.resume = None;
        self.auto_resume = false;
        waiting
    }

    /// Ends the running turn, if there is one. The queued messages pause unless the turn is
    /// `done` or the user has chosen the next one. The waiting requests are returned to be answered.
    pub fn end_turn(&mut self, done: bool) -> Vec<Sender<Option<String>>> {
        if self.prompting && !done && self.send_now.is_none() {
            self.paused = self.next_id;
        }
        self.prompting = false;
        self.stop_sent = None;
        self.take_waiting(None)
    }

    /// Whether the agent itself works. After a subagent has reported back it goes on without a turn,
    /// and its unfinished tool calls tell.
    pub fn busy(&self) -> bool {
        self.prompting || self.call_active()
    }

    /// Whether the agent or one of its subagents works. A subagent may outlast the reply.
    pub fn working(&self) -> bool {
        self.busy() || self.subagents_active()
    }

    /// Whether closing this chat would drop work in progress or queued messages. The changes to
    /// review belong to the files and stay.
    pub fn needs_close_confirm(&self) -> bool {
        self.working() || !self.queue.is_empty()
    }

    /// The name that the user gave the session that the chat holds or is about to open.
    pub fn name(&self) -> Option<&str> {
        let resuming = self.resume.as_ref().map(|entry| &entry.id);
        let id = self.session.as_ref().or(resuming)?;
        self.memory.name(&self.provider, id)
    }

    /// Whether the user has chosen the agent `id`. The default agent counts once it is started.
    pub fn chosen(&self, id: &str) -> bool {
        self.provider == id && self.memory.provider.is_some()
    }

    /// Whether the shown entries leave out thoughts and tool calls. The view of a subagent shows
    /// them all.
    pub fn concise(&self) -> bool {
        self.settings.concise && self.viewing.is_none()
    }

    /// The name of the text that says what the agent waits for, `None` when it does not wait for
    /// the user.
    pub fn waiting(&self) -> Option<&'static str> {
        if self.tools.iter().any(|tool| tool.prompt.is_some()) {
            Some(STATUS_APPROVAL)
        } else {
            let asks = self.questions.iter().any(|question| question.blocks);
            asks.then_some(STATUS_ANSWER)
        }
    }

    /// Whether the chat shows messages or tool calls of the agent or the user.
    pub fn conversation_shown(&self) -> bool {
        self.items.iter().any(|item| {
            matches!(
                item,
                Item::User(_)
                    | Item::Agent { .. }
                    | Item::Thought { .. }
                    | Item::Tool(_)
                    | Item::Subagent(_)
                    | Item::Image { .. }
            )
        })
    }

    /// Whether the running turn has a subagent at work, or a tool call that has not finished or
    /// that waits for the user.
    pub fn tool_active(&self) -> bool {
        self.turn_subagents_active() || self.call_active()
    }

    fn call_active(&self) -> bool {
        let tools = self.tools.get(self.turn_tools..).unwrap_or_default();
        tools
            .iter()
            .filter(|tool| tool.owner.is_none())
            .any(|tool| {
                tool.prompt.is_some() || matches!(tool.status.as_str(), "pending" | "in_progress")
            })
    }

    /// Adds a message to the end of the queue and returns its id.
    pub fn enqueue(
        &mut self,
        text: String,
        images: Vec<Attachment>,
        context: Vec<ContextItem>,
    ) -> u64 {
        self.next_id += 1;
        self.queue.push(Queued {
            id: self.next_id,
            steering: false,
            text,
            images,
            context,
        });
        self.next_id
    }

    /// Removes and returns the next queued message. The one of `send_now` goes first, then the
    /// oldest that is not paused.
    pub fn next_queued(&mut self) -> Option<Queued> {
        let chosen = self
            .send_now
            .take()
            .and_then(|id| self.queue.iter().position(|queued| queued.id == id));
        let paused = self.paused;
        let mut queue = self.queue.iter();
        let at =
            chosen.or_else(|| queue.position(|queued| queued.id > paused && !queued.steering))?;
        Some(self.queue.remove(at))
    }

    /// Adds an image to the end of a session.
    pub fn add_image(&mut self, owner: Owner, image: acp::Image, user: bool) {
        let pic = self.pictures.admit(&image.mime, image.data, image.bytes);
        self.items_of(owner).push(Item::Image { pic, user });
    }

    /// Lets Winc drop the images that no entry of the chat, tool call, queued message or
    /// attachment shows.
    pub fn free_pictures(&mut self) {
        if self.pictures.is_empty() {
            return;
        }
        let mut used: HashSet<String> = HashSet::new();
        let mut note = |pic: &Pic| {
            if let Some(key) = pic.key() {
                used.insert(key.to_owned());
            }
        };
        for item in self.all_items() {
            if let Item::Image { pic, .. } = item {
                note(pic);
            }
        }
        self.tools
            .iter()
            .flat_map(|tool| &tool.pics)
            .for_each(&mut note);
        let attached = self.attachments.iter().chain(&self.unnamed);
        attached.for_each(|image| note(&image.pic));
        self.queue
            .iter()
            .flat_map(|queued| &queued.images)
            .for_each(|image| note(&image.pic));
        self.pictures.retain(|key| used.contains(key));
    }

    /// Takes the requests of a session that wait for the user and marks them cancelled. The
    /// questions that its agent waits for are cancelled at once. Its tool
    /// calls that have not finished are marked cancelled too.
    pub fn take_waiting(&mut self, owner: Owner) -> Vec<Sender<Option<String>>> {
        self.questions
            .retain(|question| question.owner != owner || !question.blocks);
        let mut waiting = Vec::new();
        for tool in self.tools.iter_mut().filter(|tool| tool.owner == owner) {
            waiting.extend(tool.prompt.take().map(|prompt| prompt.answer));
            if matches!(tool.status.as_str(), "pending" | "in_progress") {
                "cancelled".clone_into(&mut tool.status);
            }
        }
        waiting
    }
}

/// Answers the waiting requests of [`State::take_waiting`] as cancelled.
pub fn answer_cancelled(waiting: Vec<Sender<Option<String>>>) {
    for answer in waiting {
        let _ = answer.send(None);
    }
}

/// The connection to Winc, the state of a chat and the list of all chats.
#[derive(Clone)]
pub struct Ctx {
    pub host: Host,
    pub state: Arc<Mutex<State>>,
    pub chats: Arc<Mutex<Chats>>,
}

impl Ctx {
    pub fn chats(&self) -> MutexGuard<'_, Chats> {
        self.chats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The same for the chat with another state.
    pub fn with(&self, state: Arc<Mutex<State>>) -> Self {
        Self {
            state,
            ..self.clone()
        }
    }

    /// Whether the page shows the chat of `state`.
    pub fn shows(&self, state: &State) -> bool {
        self.chats().shows(state.chat)
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn tr(&self, key: &str) -> String {
        self.host.tr(key).to_owned()
    }

    pub fn format(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.host.messages().format(key, args)
    }
}

/// Whether `path` is an absolute path inside the folder `root`. Links are resolved for the part
/// of the path that exists.
pub fn inside(root: &str, path: &str) -> bool {
    workspace_path(root, path).is_some()
}

/// Return the resolved file under the workspace name Winc uses for documents.
pub fn workspace_path(root: &str, path: &str) -> Option<PathBuf> {
    let given = Path::new(path);
    if !given.is_absolute() || given.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    let real_root = std::fs::canonicalize(root).ok()?;
    let mut existing = given;
    let mut rest = Vec::new();
    while let Err(error) = std::fs::symlink_metadata(existing) {
        if error.kind() != std::io::ErrorKind::NotFound {
            return None;
        }
        rest.push(existing.file_name()?);
        existing = existing.parent()?;
    }
    let mut resolved = std::fs::canonicalize(existing).ok()?;
    resolved.extend(rest.iter().rev());
    Some(Path::new(root).join(resolved.strip_prefix(real_root).ok()?))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Item, State};
    use crate::acp::{self, Update};
    use crate::pictures::{Pic, Pictures, Skip};

    #[test]
    fn queued_messages_leave_in_order_and_send_now_goes_first() {
        let mut state = State::new();
        for text in ["a", "b", "c"] {
            state.enqueue(text.to_owned(), Vec::new(), Vec::new());
        }
        state.send_now = Some(state.queue[1].id);
        let mut texts = Vec::new();
        while let Some(queued) = state.next_queued() {
            texts.push(queued.text);
        }
        assert_eq!(texts, ["b", "a", "c"]);
    }

    #[test]
    fn images_keep_their_place_between_text_chunks_and_unusable_ones_are_skipped() {
        let mut state = State::new();
        let huge = "A".repeat(4_000_100);
        let chunks: [Value; 5] = [
            json!({"type": "text", "text": "a"}),
            json!({"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo="}),
            json!({"type": "text", "text": "b"}),
            json!({"type": "image", "mimeType": "image/bmp", "data": "Qk0="}),
            json!({"type": "image", "mimeType": "image/png", "data": huge}),
        ];
        for content in chunks {
            match acp::update(&json!({"sessionUpdate": "agent_message_chunk", "content": content}))
            {
                Update::Message { id, text } => {
                    state.add_message(None, id, &text, false);
                }
                Update::Image(image) => state.add_image(None, image, false),
                other => panic!("unexpected update {other:?}"),
            }
        }
        let shape: Vec<String> = state
            .items
            .iter()
            .map(|item| match item {
                Item::Agent { text, .. } => text.clone(),
                Item::Image {
                    pic: Pic::Stored { .. },
                    ..
                } => "stored".to_owned(),
                Item::Image {
                    pic: Pic::Skipped(Skip::Unsupported),
                    ..
                } => "unsupported".to_owned(),
                Item::Image {
                    pic: Pic::Skipped(Skip::TooLarge),
                    ..
                } => "too large".to_owned(),
                _ => "other".to_owned(),
            })
            .collect();
        assert_eq!(shape, ["a", "stored", "b", "unsupported", "too large"]);
        assert_eq!(state.pictures.take_unsent().len(), 1);
    }

    #[test]
    fn a_chat_keeps_images_within_its_budget_and_frees_the_unused() {
        let mut pictures = Pictures::default();
        let names: Vec<String> = (0..12)
            .map(|n| {
                let pic = pictures.admit("image/png", format!("AAA{n}"), 3_000_000);
                pic.key().unwrap().to_owned()
            })
            .collect();
        assert!(!pictures.is_live(&names[0]));
        assert!(pictures.is_live(&names[11]));
        assert_eq!(pictures.take_unsent().len(), 11);
        assert!(pictures.take_freed().is_empty());
        pictures.retain(|key| key == names[11]);
        assert_eq!(pictures.take_freed().len(), 10);
        assert!(pictures.is_live(&names[11]));
    }

    #[test]
    fn a_finished_edit_keeps_the_diff_it_reported_before() {
        let mut state = State::new();
        let Update::Tool(pending) = acp::update(&json!({
            "sessionUpdate": "tool_call", "toolCallId": "e1", "title": "Edit `/w/a.rs`",
            "kind": "edit", "status": "pending",
            "content": [{"type": "diff", "path": "/w/a.rs", "oldText": "a", "newText": "b"}],
        })) else {
            panic!("expected a tool report");
        };
        let (at, _) = state.report_tool(None, pending);
        let Update::Tool(done) = acp::update(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "e1", "status": "completed",
            "content": [{
                "type": "content",
                "content": {"type": "text", "text": "Successfully edited file: /w/a.rs"},
            }],
        })) else {
            panic!("expected a tool report");
        };
        state.report_tool(None, done);
        assert!(matches!(
            state.tools[at].content.as_slice(),
            [acp::Content::Diff { .. }, acp::Content::Text(text)]
                if text == "Successfully edited file: /w/a.rs"
        ));
    }

    #[test]
    fn a_finished_write_keeps_the_diff_it_reported_before() {
        let mut state = State::new();
        let Update::Tool(pending) = acp::update(&json!({
            "sessionUpdate": "tool_call", "toolCallId": "w1", "title": "Write `/w/a.rs`",
            "kind": "edit", "status": "in_progress",
            "content": [{"type": "diff", "path": "/w/a.rs", "oldText": null, "newText": "a\nb"}],
        })) else {
            panic!("expected a tool report");
        };
        let (at, _) = state.report_tool(None, pending);
        let Update::Tool(done) = acp::update(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "w1", "status": "completed",
            "content": [{
                "type": "content",
                "content": {"type": "text", "text": "Successfully wrote file: /w/a.rs"},
            }],
        })) else {
            panic!("expected a tool report");
        };
        state.report_tool(None, done);
        assert!(matches!(
            state.tools[at].content.as_slice(),
            [acp::Content::Diff { .. }, acp::Content::Text(text)]
                if text == "Successfully wrote file: /w/a.rs"
        ));
    }

    #[test]
    fn a_failed_edit_shows_its_error_instead_of_the_diff() {
        let mut state = State::new();
        let Update::Tool(pending) = acp::update(&json!({
            "sessionUpdate": "tool_call", "toolCallId": "e2", "title": "Edit `/w/a.rs`",
            "kind": "edit", "status": "pending",
            "content": [{"type": "diff", "path": "/w/a.rs", "oldText": "a", "newText": "b"}],
        })) else {
            panic!("expected a tool report");
        };
        let (at, _) = state.report_tool(None, pending);
        let Update::Tool(failed) = acp::update(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "e2", "status": "failed",
            "content": [{
                "type": "content",
                "content": {"type": "text", "text": "old_string not found"},
            }],
        })) else {
            panic!("expected a tool report");
        };
        state.report_tool(None, failed);
        assert!(matches!(
            state.tools[at].content.as_slice(),
            [acp::Content::Text(text)] if text == "old_string not found"
        ));
    }

    #[test]
    fn a_tool_that_is_not_an_edit_shows_its_later_text() {
        let mut state = State::new();
        let Update::Tool(pending) = acp::update(&json!({
            "sessionUpdate": "tool_call", "toolCallId": "r1", "title": "Read `/w/a.rs`",
            "kind": "read", "status": "pending",
            "content": [{"type": "diff", "path": "/w/a.rs", "oldText": "a", "newText": "b"}],
        })) else {
            panic!("expected a tool report");
        };
        let (at, _) = state.report_tool(None, pending);
        let Update::Tool(done) = acp::update(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "r1", "status": "completed",
            "content": [{
                "type": "content",
                "content": {"type": "text", "text": "done"},
            }],
        })) else {
            panic!("expected a tool report");
        };
        state.report_tool(None, done);
        assert!(matches!(
            state.tools[at].content.as_slice(),
            [acp::Content::Text(text)] if text == "done"
        ));
    }
}
