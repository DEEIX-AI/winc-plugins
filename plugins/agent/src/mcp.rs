//! The MCP servers that every agent gets with a session: the list in `mcp.json` of the user, the
//! switches of the panel, the server for the open folder and the check of a server.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::acp::{self, AcpError, Capabilities, Connection, Incoming, Launch};
use crate::agents;
use crate::folder_server::{self, NAME};
use crate::page;
use crate::remote;
use crate::state::{Ctx, Dirty, HistoryEntry, State, Workspace, answer_cancelled};
use crate::store::{Memory, temp_suffix};
use crate::text::*;
use crate::winc;

/// The version of MCP that the check offers.
pub const VERSION: &str = "2025-06-18";
/// The longest wait for a server that is checked. The first start of a package can download it.
const CHECK_WAIT: Duration = Duration::from_secs(60);
/// The most pages of tools that the check reads.
const MAX_PAGES: usize = 10;
const TEMPLATE: &str = "{\n  \"mcpServers\": {\n  }\n}\n";

/// How the agent reaches a server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A program with its arguments and variables, which the agent starts.
    Program {
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
    },
    /// An address with the headers of its requests. `sse` is the older transport.
    Address {
        url: String,
        headers: Vec<(String, String)>,
        sse: bool,
    },
}

/// A server as `mcp.json` has it, with the references in its values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub kind: Kind,
}

/// What the last check of a server found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    Running,
    /// The names of its tools.
    Works(Vec<String>),
    Failed(String),
}

/// The checks by the folder and the name, with the server as it was.
type Checks = HashMap<(String, String), (Server, Check)>;

static CHECKS: Mutex<Option<Checks>> = Mutex::new(None);

fn checks() -> MutexGuard<'static, Option<Checks>> {
    CHECKS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The file with the servers of the user.
pub fn file() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"))
    };
    let base = base.unwrap_or_else(std::env::temp_dir);
    base.join("winc-agent").join("mcp.json")
}

fn pairs(value: &Value) -> Vec<(String, String)> {
    let map = value.as_object().into_iter().flatten();
    map.filter_map(|(name, value)| {
        let value = match value {
            Value::String(text) => text.clone(),
            Value::Number(_) | Value::Bool(_) => value.to_string(),
            _ => return None,
        };
        Some((name.clone(), value))
    })
    .collect()
}

fn server(name: &str, entry: &Value) -> Option<Server> {
    let kind = match entry["url"].as_str() {
        Some(url) => Kind::Address {
            url: url.to_owned(),
            headers: pairs(&entry["headers"]),
            sse: entry["type"] == "sse",
        },
        None => Kind::Program {
            command: entry["command"].as_str()?.to_owned(),
            args: agents::strings(&entry["args"]),
            env: pairs(&entry["env"]),
        },
    };
    Some(Server {
        name: name.to_owned(),
        kind,
    })
}

/// The servers of `mcp.json` and what is wrong with the file.
pub fn load() -> (Vec<Server>, Option<String>) {
    let text = match fs::read_to_string(file()) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
        Err(error) => return (Vec::new(), Some(error.to_string())),
    };
    if text.trim().is_empty() {
        return (Vec::new(), None);
    }
    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(error) => return (Vec::new(), Some(format!("mcp.json: {error}"))),
    };
    let (mut list, mut wrong) = (Vec::new(), None);
    for (name, entry) in value["mcpServers"].as_object().into_iter().flatten() {
        // The name of the server for the open folder is taken.
        match server(name, entry).filter(|_| name != NAME) {
            Some(_) if entry["disabled"] == true => {}
            Some(server) => list.push(server),
            None => wrong = Some(format!("mcp.json: {name}")),
        }
    }
    (list, wrong)
}

/// `text` with the values of its references: `${NAME}` is a variable, `${NAME:-text}` one with a
/// text for when it is not set, and `${file:path}` the content of a file. The error names the
/// reference without a value.
fn resolve(text: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        let Some(end) = rest[at..].find('}').map(|end| at + end) else {
            break;
        };
        out.push_str(&rest[..at]);
        let name = &rest[at + 2..end];
        let value = if let Some(path) = name.strip_prefix("file:") {
            let path = match path.strip_prefix("~/") {
                Some(rest) => std::env::home_dir().unwrap_or_default().join(rest),
                None => PathBuf::from(path),
            };
            fs::read_to_string(path)
                .ok()
                .map(|text| text.trim().to_owned())
        } else {
            let (name, other) = match name.split_once(":-") {
                Some((name, other)) => (name, Some(other.to_owned())),
                None => (name, None),
            };
            std::env::var(name)
                .ok()
                .filter(|value| !value.is_empty())
                .or(other)
        };
        out.push_str(&value.ok_or_else(|| rest[at..=end].to_owned())?);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn resolve_pairs(pairs: &[(String, String)]) -> Result<Vec<(String, String)>, String> {
    let resolved = pairs
        .iter()
        .map(|(name, value)| Ok((name.clone(), resolve(value)?)));
    resolved.collect()
}

impl Server {
    /// The server with the values of its references.
    fn resolved(&self) -> Result<Self, String> {
        let kind = match &self.kind {
            Kind::Program { command, args, env } => Kind::Program {
                command: resolve(command)?,
                args: args
                    .iter()
                    .map(|arg| resolve(arg))
                    .collect::<Result<_, _>>()?,
                env: resolve_pairs(env)?,
            },
            Kind::Address { url, headers, sse } => Kind::Address {
                url: resolve(url)?,
                headers: resolve_pairs(headers)?,
                sse: *sse,
            },
        };
        Ok(Self {
            name: self.name.clone(),
            kind,
        })
    }

    /// The command line or the address as the file has it.
    pub fn line(&self) -> String {
        match &self.kind {
            Kind::Program { command, args, .. } => {
                let launch = Launch {
                    program: command.clone(),
                    args: args.clone(),
                    env: Vec::new(),
                    input: String::new(),
                };
                agents::command_line(&launch, &[])
            }
            Kind::Address { url, .. } => url.clone(),
        }
    }

    /// Whether an agent with these capabilities can use the server.
    pub fn suits(&self, caps: &Capabilities) -> bool {
        match self.kind {
            Kind::Program { .. } => true,
            Kind::Address { sse: true, .. } => caps.mcp_sse,
            Kind::Address { sse: false, .. } => caps.mcp_http,
        }
    }

    fn to_value(&self) -> Value {
        let list = |pairs: &[(String, String)]| -> Value {
            let pairs = pairs.iter();
            pairs
                .map(|(name, value)| json!({"name": name, "value": value}))
                .collect()
        };
        match &self.kind {
            Kind::Program { command, args, env } => json!({
                "name": self.name, "command": command, "args": args, "env": list(env),
            }),
            Kind::Address { url, headers, sse } => json!({
                "type": if *sse { "sse" } else { "http" },
                "name": self.name, "url": url, "headers": list(headers),
            }),
        }
    }
}

/// The servers that the panel lists: the one for the open folder, then those of the file.
pub fn listed(ctx: &Ctx, place: Option<&Workspace>) -> (Vec<Server>, Option<String>) {
    let own = place.and_then(|place| folder_server::entry(ctx, place));
    let (list, error) = load();
    (own.into_iter().chain(list).collect(), error)
}

/// The servers for a session of the agent of the chat, as the protocol names them.
fn chosen(ctx: &Ctx, state: &State) -> Value {
    let (list, _) = listed(ctx, state.workspace.as_ref());
    let on = |server: &&Server| state.memory.mcp_on(&server.name, &state.provider);
    list.iter()
        .filter(on)
        .filter(|server| server.suits(&state.caps))
        .filter_map(|server| server.resolved().ok())
        .map(|server| server.to_value())
        .collect()
}

/// Starts the script for the server of a folder on another machine while the agent starts.
pub fn listen_early(ctx: &Ctx, place: &Workspace) {
    let on = {
        let state = ctx.lock();
        state.memory.mcp_on(NAME, &state.provider)
    };
    if let Some(host) = place.host.clone().filter(|_| on) {
        let ctx = ctx.clone();
        thread::spawn(move || folder_server::listen(&ctx, &host));
    }
}

/// Sends the request `method` that opens a session, with the servers. An agent that fails with
/// them is asked again without them.
pub fn open_session(
    ctx: &Ctx,
    conn: &Connection,
    method: &str,
    mut params: Value,
) -> Result<Value, AcpError> {
    let (servers, host) = {
        let mut state = ctx.lock();
        // Another window may have changed the switches.
        if let Some(stored) = Memory::load() {
            state.memory = stored;
        }
        let host = state
            .workspace
            .as_ref()
            .and_then(|place| place.host.clone());
        (chosen(ctx, &state), host)
    };
    let mut names = servers.as_array().into_iter().flatten();
    if let Some(host) = host
        && names.any(|server| server["name"] == NAME)
    {
        folder_server::listen(ctx, &host);
    }
    let none = servers.as_array().is_none_or(Vec::is_empty);
    params["mcpServers"] = servers.clone();
    let reply = conn.request(method, params.clone());
    let result = match reply {
        Err(error) if !none && ![acp::AUTH_REQUIRED, acp::CLOSED].contains(&error.code) => {
            params["mcpServers"] = json!([]);
            let second = conn.request(method, params);
            if second.is_ok() {
                let text = ctx.format(MCP_LEFT_OUT, &[("error", &error.message)]);
                winc::notify(&ctx.host, &text, true);
            }
            second
        }
        reply => reply,
    };
    ctx.lock().mcp_sent = Some(servers);
    result
}

/// Whether the open session has other servers than a new one would get.
pub fn outdated(ctx: &Ctx, state: &State) -> bool {
    state.session.is_some()
        && (state.mcp_sent.as_ref()).is_some_and(|sent| *sent != chosen(ctx, state))
}

/// Shows the chat and connects its agent again, with the servers as they are now.
pub fn reconnect(ctx: &Ctx) {
    let (entry, load) = {
        let mut state = ctx.lock();
        if state.working() {
            return;
        }
        crate::session::clear_overlays(&mut state);
        let keeps = state.caps.load || state.caps.resume;
        let entry = (state.session.clone())
            .filter(|_| keeps && !page::unused(&state))
            .map(|id| HistoryEntry {
                id,
                title: state.session_title.clone().unwrap_or_default(),
                time: None,
                folder: None,
            });
        (entry, state.caps.load)
    };
    crate::session::dispose(ctx);
    if entry.is_some() {
        let waiting = {
            let mut state = ctx.lock();
            let queue = std::mem::take(&mut state.queue);
            // The agent sends the whole conversation again when it loads the session.
            let waiting = if load { state.reset_chat() } else { Vec::new() };
            state.queue = queue;
            state.resume = entry;
            state.auto_resume = false;
            waiting
        };
        answer_cancelled(waiting);
    }
    crate::session::connect(ctx);
    page::render(ctx);
    page::focus_input(ctx);
}

/// Opens or closes the details of the server at `at` of the list.
pub fn show_details(ctx: &Ctx, at: usize) {
    {
        let mut state = ctx.lock();
        let (list, _) = listed(ctx, state.workspace.as_ref());
        let name = list.get(at).map(|server| server.name.clone());
        state.mcp_shown = name.filter(|name| state.mcp_shown.as_ref() != Some(name));
    }
    page::touch(ctx, &[Dirty::Mcp]);
}

/// What the last check of `server` found in the folder of the chat.
pub fn check_of(state: &State, server: &Server) -> Option<Check> {
    let place = state.workspace.as_ref()?.key();
    let checks = checks();
    let (known, check) = checks.as_ref()?.get(&(place, server.name.clone()))?;
    (known == server).then(|| check.clone())
}

/// Reads all tools of a server that answers through `ask`.
fn tools(mut ask: impl FnMut(Value) -> Result<Value, String>) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    let mut params = json!({});
    for _ in 0..MAX_PAGES {
        let reply = ask(params)?;
        let list = reply["tools"].as_array().into_iter().flatten();
        names.extend(list.filter_map(|tool| tool["name"].as_str().map(str::to_owned)));
        let Some(next) = reply["nextCursor"].as_str() else {
            break;
        };
        params = json!({"cursor": next});
    }
    Ok(names)
}

fn hello() -> Value {
    json!({
        "protocolVersion": VERSION,
        "capabilities": {},
        "clientInfo": {"name": "winc-agent", "version": env!("CARGO_PKG_VERSION")},
    })
}

fn check_program(ctx: &Ctx, place: &Workspace, launch: Launch) -> Result<Vec<String>, String> {
    let (launch, cwd) = match &place.host {
        Some(host) => (
            remote::wrap(host, &place.path, &launch),
            remote::local_dir(),
        ),
        None => (
            Launch {
                program: agents::found(&launch.program),
                ..launch
            },
            place.path.clone(),
        ),
    };
    let program = launch.program.clone();
    let conn = Connection::spawn(&launch, &cwd, |conn, message| {
        if let Incoming::Request { id, method, .. } = message {
            let reply = match method.as_str() {
                "ping" => Ok(json!({})),
                _ => Err(AcpError::new(acp::METHOD_NOT_FOUND, "Method not found")),
            };
            conn.respond(&id, reply);
        }
    })
    .map_err(|error| agents::spawn_failure(ctx, &program, &error))?;
    let (done, finished) = std::sync::mpsc::channel::<()>();
    let watched = conn.clone();
    let watch = thread::spawn(move || {
        let late = finished.recv_timeout(CHECK_WAIT).is_err();
        watched.end(None);
        late
    });
    let ask = |method: &str, params| {
        conn.request(method, params).map_err(|error| {
            let output = conn.error_output();
            if error.code == acp::CLOSED && !output.is_empty() {
                agents::tail(&output, 600).to_owned()
            } else {
                error.message
            }
        })
    };
    let result = ask("initialize", hello()).and_then(|_| {
        conn.notify("notifications/initialized", json!({}));
        tools(|params| ask("tools/list", params))
    });
    let _ = done.send(());
    if watch.join().unwrap_or(false) {
        return Err(ctx.tr(MCP_TIMEOUT));
    }
    result
}

/// A value in the settings of `curl`.
fn quoted(text: &str) -> String {
    let text = text.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", text.replace(['\r', '\n'], " "))
}

/// Posts `message` to a server and returns the result of its reply and the id of the session.
fn post(
    url: &str,
    headers: &[(String, String)],
    message: &Value,
) -> Result<(Value, Option<String>), String> {
    let mut settings = format!("url = {}\n", quoted(url));
    let fixed = [
        ("Content-Type", "application/json"),
        ("Accept", "application/json, text/event-stream"),
    ];
    let fixed = fixed.map(|(name, value)| (name.to_owned(), value.to_owned()));
    for (name, value) in fixed.iter().chain(headers) {
        settings.push_str(&format!(
            "header = {}\n",
            quoted(&format!("{name}: {value}"))
        ));
    }
    settings.push_str(&format!("data-raw = {}\n", quoted(&message.to_string())));
    let mut command = Command::new(agents::command_name("curl"));
    command.args([
        "-sS",
        "-m",
        "30",
        "--proto",
        "=http,https",
        "-D",
        "-",
        "-K",
        "-",
    ]);
    remote::hide_console(&mut command);
    // The settings hold the headers, which the command line would show to other programs.
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(settings.as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    let text = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    let mut parts = text.split("\n\n");
    // Each response before the last one, such as `100 Continue`, has a head of its own.
    let head = parts
        .by_ref()
        .take_while(|part| part.starts_with("HTTP/"))
        .last();
    let Some(head) = head else {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    };
    let body = &text[text.find(head).unwrap_or(0) + head.len()..];
    let status = head.split_whitespace().nth(1).unwrap_or_default();
    if !status.starts_with('2') {
        return Err(format!("HTTP {status}"));
    }
    let session = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.eq_ignore_ascii_case("mcp-session-id")).then(|| value.trim().to_owned())
    });
    let events = body
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .chain([body]);
    let reply = events
        .filter_map(|text| serde_json::from_str::<Value>(text.trim()).ok())
        .find(|reply| reply["id"] == message["id"] && !reply["id"].is_null());
    match reply {
        Some(reply) if reply["error"].is_object() => Err(reply["error"]["message"]
            .as_str()
            .unwrap_or("error")
            .to_owned()),
        Some(mut reply) => Ok((reply["result"].take(), session)),
        None if message["id"].is_null() => Ok((Value::Null, session)),
        None => Err(format!("HTTP {status}")),
    }
}

fn check_address(url: &str, headers: &[(String, String)]) -> Result<Vec<String>, String> {
    let message = |id: Value, method: &str, params: Value| {
        let mut message = json!({"jsonrpc": "2.0", "method": method, "params": params});
        if !id.is_null() {
            message["id"] = id;
        }
        message
    };
    let mut headers = headers.to_vec();
    let (reply, session) = post(url, &headers, &message(json!(1), "initialize", hello()))?;
    let version = reply["protocolVersion"].as_str().unwrap_or(VERSION);
    headers.push(("MCP-Protocol-Version".to_owned(), version.to_owned()));
    headers.extend(session.map(|id| ("Mcp-Session-Id".to_owned(), id)));
    let ready = message(Value::Null, "notifications/initialized", json!({}));
    post(url, &headers, &ready)?;
    let mut id = 1;
    tools(|params| {
        id += 1;
        post(url, &headers, &message(json!(id), "tools/list", params)).map(|(reply, _)| reply)
    })
}

/// Whether the check can reach the server: the older transport for addresses has none.
pub fn can_check(server: &Server) -> bool {
    !matches!(server.kind, Kind::Address { sse: true, .. })
}

/// Checks every listed server that is switched on for an agent, all at the same time.
pub fn check_all(ctx: &Ctx) {
    check(ctx, true);
}

/// The same, without the servers that have a result when `again` is not set.
fn check(ctx: &Ctx, again: bool) {
    let Some(place) = ctx.lock().workspace.clone() else {
        return;
    };
    let memory = ctx.lock().memory.clone();
    let (list, _) = listed(ctx, Some(&place));
    let wanted = |server: &Server| can_check(server) && !memory.mcp_off_for_all(&server.name);
    for server in list.into_iter().filter(wanted) {
        let key = (place.key(), server.name.clone());
        let note = {
            let ctx = ctx.clone();
            move |server: &Server, check: Check| {
                (checks().get_or_insert_with(HashMap::new))
                    .insert(key.clone(), (server.clone(), check));
                page::touch(&ctx, &[Dirty::Mcp]);
            }
        };
        let known = check_of(&ctx.lock(), &server);
        if known.is_some_and(|known| !again || known == Check::Running) {
            continue;
        }
        note(&server, Check::Running);
        let (ctx, place) = (ctx.clone(), place.clone());
        thread::spawn(move || {
            let found = match server.resolved() {
                Err(name) => Err(ctx.format(MCP_NO_VALUE, &[("name", &name)])),
                Ok(Server { kind, .. }) => match kind {
                    Kind::Program { command, args, env } => {
                        if let Some(host) = place.host.as_ref().filter(|_| server.name == NAME) {
                            folder_server::listen(&ctx, host);
                        }
                        let launch = Launch {
                            program: command,
                            args,
                            env,
                            input: String::new(),
                        };
                        check_program(&ctx, &place, launch)
                    }
                    Kind::Address { url, headers, .. } => check_address(&url, &headers),
                },
            };
            note(&server, found.map_or_else(Check::Failed, Check::Works));
        });
    }
}

/// Shows the servers in place of the chat, or the chat again. The page follows the file while the
/// servers are shown.
pub fn toggle(ctx: &Ctx) {
    let open = {
        let mut state = ctx.lock();
        let open = !state.mcp_open;
        crate::session::clear_overlays(&mut state);
        state.mcp_open = open;
        open
    };
    page::render(ctx);
    if !open {
        page::focus_input(ctx);
        return;
    }
    check_all(ctx);
    let time = || -> Option<SystemTime> { fs::metadata(file()).ok()?.modified().ok() };
    let mut seen = time();
    let shown = || {
        let state = ctx.lock();
        state.mcp_open && ctx.shows(&state)
    };
    while shown() {
        thread::sleep(Duration::from_secs(1));
        let now = time();
        if now != seen {
            seen = now;
            page::touch(ctx, &[Dirty::Mcp]);
            check(ctx, false);
        }
    }
}

/// Opens `mcp.json` in the editor. A missing one is created.
pub fn edit(ctx: &Ctx) {
    let path = file();
    if !path.exists() {
        let part = path.with_extension(format!("{}.part", temp_suffix()));
        let made = (path.parent().map_or(Ok(()), fs::create_dir_all))
            .and_then(|()| fs::write(&part, TEMPLATE))
            .and_then(|()| fs::rename(&part, &path));
        if let Err(error) = made {
            winc::notify(&ctx.host, &error.to_string(), true);
            return;
        }
    }
    let path = path.to_string_lossy();
    winc::open_file(&ctx.host, &Workspace::local(""), &path, Some(1));
}

/// Switches the server at `at` of the list on or off, for one agent or for all.
pub fn switch(ctx: &Ctx, at: usize, agent: Option<usize>, on: bool) {
    let place = ctx.lock().workspace.clone();
    let (list, _) = listed(ctx, place.as_ref());
    let Some(server) = list.get(at) else {
        return;
    };
    let name = server.name.clone();
    let memory = {
        let mut state = ctx.lock();
        let agent = agent.and_then(|at| state.agents.get(at).map(|agent| agent.id.clone()));
        let change = |memory: &mut Memory| memory.switch_mcp(&name, agent.as_deref(), on);
        state.memory.update(change);
        state.memory.clone()
    };
    for chat in crate::chats::all(ctx) {
        chat.lock().memory = memory.clone();
    }
    page::touch(ctx, &[Dirty::Mcp]);
    if on {
        check(ctx, false);
    }
}
