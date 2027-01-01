//! The client side of the Agent Client Protocol, version 1: JSON-RPC 2.0 messages, one per line,
//! over the standard streams of an agent process, and the typed readers of the payloads.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{
    AtomicBool, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::terminals::shell_word;

pub const AUTH_REQUIRED: i64 = -32000;
pub const NOT_FOUND: i64 = -32002;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL: i64 = -32603;
/// The code of the error of a request that the end of the agent process cut short.
pub const CLOSED: i64 = -32099;
const STDERR_TAIL: usize = 4000;
const MAX_STDOUT_LINE: usize = 64 << 20;
const MAX_STDERR_LINE: usize = 64 << 10;
/// How long a stopped agent has to end its commands and leave. Winc waits 2 seconds for the
/// plugin when it closes.
const EXIT_GRACE: Duration = Duration::from_millis(1500);

enum ReadLine {
    Eof,
    Ok,
    TooLong,
}

/// Reads up to `\n` into `buf`, capping stored bytes at `max` and draining any remainder of an
/// overlong line without growing `buf`.
fn read_line_capped(
    reader: &mut impl BufRead,
    buf: &mut Vec<u8>,
    max: usize,
) -> std::io::Result<ReadLine> {
    buf.clear();
    let mut read_any = false;
    let mut overflow = false;
    loop {
        let chunk = match reader.fill_buf() {
            Ok([]) => {
                return Ok(if !read_any {
                    ReadLine::Eof
                } else if overflow {
                    ReadLine::TooLong
                } else {
                    ReadLine::Ok
                });
            }
            Ok(chunk) => chunk,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        read_any = true;
        let (take, done) = match chunk.iter().position(|&b| b == b'\n') {
            Some(at) => (at + 1, true),
            None => (chunk.len(), false),
        };
        if !overflow {
            if buf.len() + take <= max {
                buf.extend_from_slice(&chunk[..take]);
            } else {
                let room = max.saturating_sub(buf.len());
                buf.extend_from_slice(&chunk[..room]);
                overflow = true;
            }
        }
        reader.consume(take);
        if done {
            return Ok(if overflow {
                ReadLine::TooLong
            } else {
                ReadLine::Ok
            });
        }
    }
}

#[cfg(unix)]
fn kill_group(pid: u32) {
    unsafe extern "C" {
        fn killpg(pgrp: i32, sig: i32) -> i32;
    }
    if let Ok(pgrp) = i32::try_from(pid)
        && pgrp > 0
    {
        // SIGKILL is 9 on every Unix platform.
        unsafe {
            killpg(pgrp, 9);
        }
    }
}

pub(crate) fn kill_child(child: &mut Child) {
    #[cfg(unix)]
    kill_group(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

/// Starts a shell that kills the process group `agent` when its input ends without a line, as
/// when this process is killed.
#[cfg(unix)]
fn guard(agent: u32) -> Option<Child> {
    use std::os::unix::process::CommandExt;
    Command::new("/bin/sh")
        .args(["-c", "read -r _ || kill -9 \"-$1\"", "sh"])
        .arg(agent.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()
}

/// An error object of a JSON-RPC reply.
#[derive(Debug, Clone)]
pub struct AcpError {
    pub code: i64,
    pub message: String,
}

impl AcpError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn from_value(error: &Value) -> Self {
        let mut message = error["message"].as_str().unwrap_or_default().to_owned();
        if let Some(details) = error["data"]["details"].as_str() {
            message = format!("{message} ({details})");
        } else if let Some(details) = error["data"].as_str() {
            message = format!("{message} ({details})");
        }
        Self::new(error["code"].as_i64().unwrap_or(INTERNAL), message)
    }

    fn to_value(&self) -> Value {
        json!({"code": self.code, "message": self.message})
    }
}

/// A message of the agent that is not a reply.
pub enum Incoming {
    Notification {
        method: String,
        params: Value,
    },
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    /// The agent closed its output.
    Closed,
}

/// The program and environment of an agent process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Text written to the standard input of the process before any message.
    pub input: String,
}

type Waiting = Sender<Result<Value, AcpError>>;

/// A running agent process and its requests in flight.
pub struct Connection {
    child: Mutex<Child>,
    stdin: Mutex<Option<ChildStdin>>,
    next: AtomicU64,
    pending: Mutex<HashMap<u64, Waiting>>,
    stopped: AtomicBool,
    errors: Mutex<String>,
    #[cfg(unix)]
    guard: Mutex<Option<Child>>,
}

impl Connection {
    /// Starts the agent in `cwd`. `sink` receives each message on the thread that reads the
    /// output of the agent, so it must not block.
    pub fn spawn(
        launch: &Launch,
        cwd: &str,
        sink: impl Fn(&Arc<Self>, Incoming) + Send + 'static,
    ) -> std::io::Result<Arc<Self>> {
        let mut command = Command::new(&launch.program);
        command
            .args(&launch.args)
            .envs(launch.env.iter().map(|(k, v)| (k, v)))
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn()?;
        #[cfg(unix)]
        let guard = guard(child.id());
        let mut stdin = child.stdin.take();
        if let Some(pipe) = stdin.as_mut().filter(|_| !launch.input.is_empty()) {
            let _ = pipe.write_all(launch.input.as_bytes());
        }
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let (Some(stdout), Some(stderr)) = (stdout, stderr) else {
            kill_child(&mut child);
            return Err(std::io::Error::other("the process has no output pipes"));
        };
        let conn = Arc::new(Self {
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            next: AtomicU64::new(0),
            pending: Mutex::default(),
            stopped: AtomicBool::new(false),
            errors: Mutex::default(),
            #[cfg(unix)]
            guard: Mutex::new(guard),
        });
        let reader = conn.clone();
        thread::spawn(move || {
            let mut input = BufReader::new(stdout);
            let mut line = Vec::new();
            loop {
                match read_line_capped(&mut input, &mut line, MAX_STDOUT_LINE) {
                    Ok(ReadLine::Ok) => {
                        if let Ok(message) = serde_json::from_slice::<Value>(&line) {
                            reader.route(message, &sink);
                        }
                    }
                    Ok(ReadLine::TooLong) => {}
                    Ok(ReadLine::Eof) | Err(_) => break,
                }
                if line.capacity() > 1 << 20 {
                    line.clear();
                    line.shrink_to(64 * 1024);
                }
            }
            reader.finish();
            sink(&reader, Incoming::Closed);
        });
        let tail = conn.clone();
        thread::spawn(move || {
            let mut input = BufReader::new(stderr);
            let mut line = Vec::new();
            while let Ok(ReadLine::Ok | ReadLine::TooLong) =
                read_line_capped(&mut input, &mut line, MAX_STDERR_LINE)
            {
                let mut errors = tail.errors.lock().unwrap_or_else(PoisonError::into_inner);
                errors.push_str(&String::from_utf8_lossy(&line));
                if errors.len() > STDERR_TAIL {
                    let mut cut = errors.len() - STDERR_TAIL;
                    while !errors.is_char_boundary(cut) {
                        cut += 1;
                    }
                    errors.drain(..cut);
                }
            }
        });
        Ok(conn)
    }

    fn route(self: &Arc<Self>, mut message: Value, sink: &impl Fn(&Arc<Self>, Incoming)) {
        let params = message
            .get_mut("params")
            .map(Value::take)
            .unwrap_or_default();
        match (message["method"].as_str(), message.get("id")) {
            (Some(method), Some(id)) => sink(
                self,
                Incoming::Request {
                    id: id.clone(),
                    method: method.to_owned(),
                    params,
                },
            ),
            (Some(method), None) => sink(
                self,
                Incoming::Notification {
                    method: method.to_owned(),
                    params,
                },
            ),
            (None, Some(id)) => {
                let Some(waiting) = id.as_u64().and_then(|id| self.lock_pending().remove(&id))
                else {
                    return;
                };
                let reply = match message.get("error") {
                    Some(error) => Err(AcpError::from_value(error)),
                    None => Ok(message["result"].take()),
                };
                let _ = waiting.send(reply);
            }
            _ => {}
        }
    }

    fn lock_pending(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Waiting>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn clear_pending(&self) {
        let waiters = std::mem::take(&mut *self.lock_pending());
        drop(waiters);
    }

    fn finish(&self) {
        self.clear_pending();
        if let Ok(mut child) = self.child.lock()
            && child.try_wait().ok().flatten().is_none()
        {
            kill_child(&mut child);
        }
        self.dismiss_guard();
    }

    /// Ends the guard without killing the process group of the agent.
    fn dismiss_guard(&self) {
        #[cfg(unix)]
        if let Some(mut guard) = (self.guard.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            if let Some(mut pipe) = guard.stdin.take() {
                let _ = pipe.write_all(b"\n");
            }
            let _ = guard.wait();
        }
    }

    fn write(&self, message: &Value) -> Result<(), AcpError> {
        let mut text = serde_json::to_string(message).unwrap_or_default();
        text.push('\n');
        let mut stdin = self.stdin.lock().unwrap_or_else(PoisonError::into_inner);
        let closed = || AcpError::new(CLOSED, "The agent process has ended.");
        let pipe = stdin.as_mut().ok_or_else(closed)?;
        pipe.write_all(text.as_bytes())
            .and_then(|()| pipe.flush())
            .map_err(|_| closed())
    }

    /// Sends a request and waits for its reply.
    pub fn request(&self, method: &str, params: Value) -> Result<Value, AcpError> {
        if self.stopped.load(Acquire) {
            return Err(AcpError::new(CLOSED, "The agent process has ended."));
        }
        let id = self.next.fetch_add(1, Relaxed) + 1;
        let (tx, rx) = channel();
        self.lock_pending().insert(id, tx);
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        if let Err(error) = self.write(&message) {
            self.lock_pending().remove(&id);
            return Err(error);
        }
        if self.stopped.load(Acquire) {
            self.clear_pending();
        }
        rx.recv()
            .unwrap_or_else(|_| Err(AcpError::new(CLOSED, "The agent process has ended.")))
    }

    pub fn notify(&self, method: &str, params: Value) {
        let _ = self.write(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    /// Answers a request of the agent.
    pub fn respond(&self, id: &Value, result: Result<Value, AcpError>) {
        let message = match result {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error.to_value()}),
        };
        let _ = self.write(&message);
    }

    /// Ends the process and waits for it. The running turn of the session `turn` is cancelled
    /// and the input closed, so that the agent can end the commands it started. It is killed
    /// when it is still there after [`EXIT_GRACE`].
    pub fn end(self: &Arc<Self>, turn: Option<String>) {
        self.stopped.store(true, Release);
        // A write blocks while the agent does not read its input, until the process is killed.
        let conn = self.clone();
        thread::spawn(move || {
            if let Some(session) = turn {
                conn.notify("session/cancel", json!({"sessionId": session}));
            }
            conn.stdin
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
        });
        let deadline = Instant::now() + EXIT_GRACE;
        while let Ok(mut child) = self.child.lock()
            && child.try_wait().ok().flatten().is_none()
        {
            if Instant::now() >= deadline {
                kill_child(&mut child);
                break;
            }
            drop(child);
            thread::sleep(Duration::from_millis(20));
        }
        self.clear_pending();
        self.dismiss_guard();
    }

    /// [`Connection::end`] on a thread of its own.
    pub fn stop(self: &Arc<Self>, turn: Option<String>) {
        self.stopped.store(true, Release);
        let conn = self.clone();
        thread::spawn(move || conn.end(turn));
    }

    /// Whether [`Connection::end`] or [`Connection::stop`] ended the process.
    pub fn was_stopped(&self) -> bool {
        self.stopped.load(Acquire)
    }

    /// The end of what the agent wrote to its error output.
    pub fn error_output(&self) -> String {
        self.errors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .trim()
            .to_owned()
    }
}

/// A way to sign in that the agent offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthMethod {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: AuthKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthKind {
    /// The agent signs in itself after `authenticate`.
    Agent,
    /// The user runs the agent with these extra arguments and variables in a terminal.
    Terminal {
        args: Vec<String>,
        env: Vec<(String, String)>,
    },
}

/// What the agent can do with past sessions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// `session/list` is available.
    pub list: bool,
    /// `session/load` is available and replays the conversation.
    pub load: bool,
    /// `session/resume` is available and replays nothing.
    pub resume: bool,
    /// `session/close` is available and frees what a session holds.
    pub close: bool,
    /// `session/delete` is available and removes a past session.
    pub delete: bool,
    /// `session/set_title` is available and stores the title the user gives.
    pub title: bool,
    /// `_session/steering` is available and adds a message to the running turn.
    pub steering: bool,
    /// Prompts may contain images.
    pub image: bool,
    /// Prompts may contain resources with their text.
    pub embedded_context: bool,
    /// The agent reaches MCP servers by their address.
    pub mcp_http: bool,
    /// The same with the older transport.
    pub mcp_sse: bool,
}

/// The session capabilities of an `initialize` result.
pub fn capabilities(init: &Value) -> Capabilities {
    let caps = &init["agentCapabilities"];
    let session = &caps["sessionCapabilities"];
    Capabilities {
        list: session["list"].is_object() || session["list"] == true,
        load: caps["loadSession"] == true,
        resume: session["resume"].is_object() || session["resume"] == true,
        close: session["close"].is_object() || session["close"] == true,
        delete: session["delete"].is_object() || session["delete"] == true,
        title: session["title"].is_object() || session["title"] == true,
        steering: init["_meta"]["steering"]["supported"] == true,
        image: caps["promptCapabilities"]["image"] == true,
        embedded_context: caps["promptCapabilities"]["embeddedContext"] == true,
        mcp_http: caps["mcpCapabilities"]["http"] == true,
        mcp_sse: caps["mcpCapabilities"]["sse"] == true,
    }
}

/// A session of a `session/list` result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedSession {
    pub id: String,
    pub cwd: String,
    pub title: Option<String>,
    /// Seconds since the Unix epoch.
    pub updated: Option<i64>,
}

/// The title of a session, `None` when it is missing or blank.
fn session_title(info: &Value) -> Option<String> {
    let title = info["title"].as_str()?.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

/// The text of the text blocks of a compaction summary, `None` when there is no field. The field
/// holds an array of blocks, or the single block of a chunk.
fn summary_text(blocks: &Value) -> Option<String> {
    if blocks["type"].as_str() == Some("text")
        && let Some(part) = blocks["text"].as_str()
    {
        return Some(part.to_owned());
    }
    let blocks = blocks.as_array()?;
    let mut text = String::new();
    for block in blocks {
        if block["type"].as_str() == Some("text")
            && let Some(part) = block["text"].as_str()
        {
            text.push_str(part);
        }
    }
    Some(text)
}

/// A `notice` update. One without a title is left out.
fn notice_update(update: &Value) -> Update {
    let title = update["title"].as_str().unwrap_or_default().trim();
    if title.is_empty() {
        return Update::Ignored;
    }
    Update::Notice {
        severity: update["severity"].as_str().unwrap_or("info").to_owned(),
        title: title.to_owned(),
        description: update["description"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    }
}

/// A `compaction_update`. One without an id is left out. The patch fields tell an omitted field
/// from one that clears the stored value: an omitted `summary` or `error` stays `None`, a `null`
/// becomes a cleared value.
fn compaction_update(update: &Value) -> Option<Update> {
    let id = update["compactionId"].as_str()?;
    let error = match update.get("error") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(value) => Some(
            value
                .as_str()
                .filter(|error| !error.is_empty())
                .map(str::to_owned),
        ),
    };
    let summary = match update.get("summary") {
        None => None,
        Some(Value::Null) => Some(String::new()),
        Some(value) => summary_text(value),
    };
    (!id.is_empty()).then_some(Update::Compaction(Compaction {
        id: id.to_owned(),
        status: update["status"]
            .as_str()
            .unwrap_or("in_progress")
            .to_owned(),
        error,
        summary,
        replace: true,
    }))
}

/// A `compaction_summary_chunk` that appends to the summary of a compaction.
fn compaction_chunk(update: &Value) -> Option<Update> {
    let id = update["compactionId"].as_str()?;
    (!id.is_empty()).then_some(Update::Compaction(Compaction {
        id: id.to_owned(),
        status: String::new(),
        error: None,
        summary: summary_text(&update["content"]),
        replace: false,
    }))
}

/// The sessions of a `session/list` result and the cursor of the next page.
pub fn listed_sessions(result: &Value) -> (Vec<ListedSession>, Option<String>) {
    let list = result["sessions"].as_array().map(Vec::as_slice);
    let sessions = list
        .unwrap_or_default()
        .iter()
        .filter_map(|item| {
            Some(ListedSession {
                id: item["sessionId"].as_str()?.to_owned(),
                cwd: item["cwd"].as_str().unwrap_or_default().to_owned(),
                title: session_title(item),
                updated: item["updatedAt"].as_str().and_then(unix_time),
            })
        })
        .collect();
    let next = result["nextCursor"]
        .as_str()
        .filter(|cursor| !cursor.is_empty())
        .map(str::to_owned);
    (sessions, next)
}

/// Seconds since the Unix epoch of an ISO 8601 time such as `2025-10-29T14:22:15Z`. A fraction
/// of a second is ignored and an offset such as `+02:00` is applied.
fn unix_time(text: &str) -> Option<i64> {
    let (date, time) = text.split_once(['T', ' '])?;
    let mut parts = date.split('-');
    let (year, month, day) = (
        parts.next()?.parse::<i64>().ok()?,
        parts.next()?.parse::<i64>().ok()?,
        parts.next()?.parse::<i64>().ok()?,
    );
    let at = time.find(['Z', '+', '-']).unwrap_or(time.len());
    let (clock, zone) = time.split_at(at);
    let mut fields = clock.split(':');
    let hour = fields.next()?.parse::<i64>().ok()?;
    let minute = fields.next()?.parse::<i64>().ok()?;
    let second = fields
        .next()
        .and_then(|second| second.split('.').next()?.parse::<i64>().ok())
        .unwrap_or(0);
    let offset = match zone.as_bytes().first() {
        Some(sign @ (b'+' | b'-')) => {
            let (h, m) = zone[1..].split_once(':').unwrap_or((&zone[1..], "0"));
            let seconds = h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60;
            if *sign == b'+' { seconds } else { -seconds }
        }
        _ => 0,
    };
    // Days since 1970-01-01 of a date of the proleptic Gregorian calendar.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let year_of_era = y - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

/// The sign-in methods of an `initialize` result. Methods of other types are left out.
pub fn auth_methods(value: &Value) -> Vec<AuthMethod> {
    let text = |item: &Value, key: &str| item[key].as_str().unwrap_or_default().to_owned();
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .filter_map(|item| {
            let id = text(item, "id");
            if id.is_empty() {
                return None;
            }
            let kind = match item["type"].as_str() {
                None | Some("agent") => AuthKind::Agent,
                Some("terminal") => AuthKind::Terminal {
                    args: item["args"]
                        .as_array()
                        .map(|args| {
                            args.iter()
                                .filter_map(|arg| arg.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default(),
                    env: environment(&item["env"]),
                },
                Some(_) => return None,
            };
            let name = text(item, "name");
            Some(AuthMethod {
                name: if name.is_empty() { id.clone() } else { name },
                description: text(item, "description"),
                id,
                kind,
            })
        })
        .collect()
}

fn environment(value: &Value) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = match value {
        Value::Object(map) => map
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                Some((
                    item["name"].as_str()?.to_owned(),
                    item["value"].as_str()?.to_owned(),
                ))
            })
            .collect(),
        _ => Vec::new(),
    };
    pairs.sort();
    pairs
}

/// A session setting with a fixed set of values: a config option of type `select`, or the
/// session modes of agents that only offer those.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub name: String,
    /// What the option does, empty where the agent does not say.
    pub about: String,
    pub category: Option<String>,
    /// `(value, name)` pairs.
    pub values: Vec<(String, String)>,
    /// The description of each value, empty where the agent gives none.
    pub notes: Vec<String>,
    pub current: String,
    /// Whether the values are session modes, which are set with `session/set_mode`.
    pub legacy_mode: bool,
}

impl Choice {
    pub fn index(&self) -> Option<usize> {
        self.values
            .iter()
            .position(|(value, _)| *value == self.current)
    }
}

/// The select options of a `configOptions` list, in the order of the agent.
pub fn config_options(value: &Value) -> Vec<Choice> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .filter(|item| item["type"] == "select")
        .filter_map(|item| {
            let mut values = Vec::new();
            let mut notes = Vec::new();
            for entry in item["options"].as_array()? {
                let group = entry["options"].as_array();
                for option in group.map_or(std::slice::from_ref(entry), Vec::as_slice) {
                    values.push((
                        option["value"].as_str()?.to_owned(),
                        option["name"].as_str().unwrap_or_default().to_owned(),
                    ));
                    let note = option["description"].as_str().unwrap_or_default();
                    notes.push(note.trim().to_owned());
                }
            }
            let id = item["id"].as_str()?.to_owned();
            let name = item["name"].as_str().unwrap_or(&id).to_owned();
            let about = item["description"].as_str().unwrap_or_default();
            Some(Choice {
                about: about.trim().to_owned(),
                category: item["category"].as_str().map(str::to_owned),
                current: item["currentValue"].as_str()?.to_owned(),
                id,
                name,
                values,
                notes,
                legacy_mode: false,
            })
        })
        .collect()
}

/// The session modes of a `session/new` result as one choice.
pub fn session_modes(value: &Value) -> Option<Choice> {
    let values: Vec<(String, String)> = value["availableModes"]
        .as_array()?
        .iter()
        .filter_map(|mode| {
            let id = mode["id"].as_str()?;
            Some((
                id.to_owned(),
                mode["name"].as_str().unwrap_or(id).to_owned(),
            ))
        })
        .collect();
    let current = value["currentModeId"].as_str()?.to_owned();
    (!values.is_empty()).then(|| Choice {
        id: "mode".to_owned(),
        name: "Mode".to_owned(),
        about: String::new(),
        category: Some("mode".to_owned()),
        notes: vec![String::new(); values.len()],
        values,
        current,
        legacy_mode: true,
    })
}

/// A piece of what a tool call produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    Diff {
        path: String,
        old: Option<String>,
        new: String,
    },
    /// The terminal of a `terminal/create` request, by the id the agent knows it by.
    Terminal(String),
}

/// An image of a content block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub mime: String,
    /// Standard base64. Empty when the image is larger than [`crate::pictures::MAX_BYTES`].
    pub data: String,
    /// The size of the image after decoding.
    pub bytes: usize,
}

/// The image of a content block, `None` for a block of another type or without inline data.
fn image(block: &Value) -> Option<Image> {
    if block["type"] != "image" {
        return None;
    }
    let data = block["data"].as_str().filter(|data| !data.is_empty())?;
    let bytes = data.trim_end_matches('=').len() * 3 / 4;
    Some(Image {
        mime: block["mimeType"].as_str().unwrap_or_default().to_owned(),
        data: if bytes > crate::pictures::MAX_BYTES {
            String::new()
        } else {
            data.to_owned()
        },
        bytes,
    })
}

/// The reported fields of a tool call. A field that is `None` was not reported.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolReport {
    pub id: String,
    pub title: Option<String>,
    pub status: Option<String>,
    pub kind: Option<String>,
    pub content: Option<Vec<Content>>,
    /// The images among the content, reported together with it.
    pub images: Option<Vec<Image>>,
    /// The raw input of the tool as indented JSON.
    pub input: Option<String>,
    /// The command line among the raw input.
    pub command: Option<String>,
    /// File location, pattern, query or URL extracted from ACP `locations` / `rawInput`.
    pub target: Option<String>,
}

/// The reported fields of a child session. A field that is `None` was not reported, and one that
/// holds `None` was cleared.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubagentReport {
    pub session: String,
    pub title: Option<Option<String>>,
    pub description: Option<Option<String>>,
    pub cwd: Option<Option<String>>,
    /// Whether the client may cancel the work of the child alone.
    pub cancel: Option<bool>,
    /// The state of the work, named like the status of a tool call, or `unknown`, and the
    /// message of its error.
    pub work: Option<(&'static str, Option<String>)>,
}

/// An entry of the plan of the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanEntry {
    pub text: String,
    pub status: String,
}

/// An identified plan from `plan_update`, either a checklist or a Markdown document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanUpdate {
    pub id: String,
    pub entries: Vec<PlanEntry>,
    pub content: Option<String>,
}

/// A context compaction that the agent reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compaction {
    /// The id that the agent gave the compaction.
    pub id: String,
    /// The status of the update, empty on a summary chunk.
    pub status: String,
    /// Why the compaction failed. `Some(None)` clears a known error, `None` leaves it unchanged.
    pub error: Option<Option<String>>,
    /// The summary of this update, if it carries one. `Some("")` clears the stored summary.
    pub summary: Option<String>,
    /// Whether `summary` replaces the summary built so far, or a chunk appends to it.
    pub replace: bool,
}

/// A command the agent offers in a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCommand {
    /// The name without the leading slash.
    pub name: String,
    pub description: String,
}

/// What a `session/update` notification says.
#[derive(Debug, PartialEq, Eq)]
pub enum Update {
    Message {
        id: Option<String>,
        text: String,
    },
    /// A message of the user, replayed when a stored session is loaded.
    UserMessage {
        id: Option<String>,
        text: String,
    },
    Thought {
        id: Option<String>,
        text: String,
    },
    /// An image in a message of the agent.
    Image(Image),
    /// An image in a message of the user, replayed when a stored session is loaded.
    UserImage(Image),
    Tool(ToolReport),
    Plan(Vec<PlanEntry>),
    /// An identified plan that replaces the plan with the same `id`.
    PlanUpdate(PlanUpdate),
    /// Removal of the identified plan with this `id`.
    PlanRemoved(String),
    Options(Vec<Choice>),
    Mode(String),
    Commands(Vec<AgentCommand>),
    /// The tokens in the context of the session and the most it holds.
    Usage {
        used: u64,
        size: u64,
    },
    /// The title that the agent gives the session.
    Title(String),
    /// A live user-facing notice that is not part of the session history.
    Notice {
        /// `info`, `warning`, `error`, or another value that the agent chose.
        severity: String,
        title: String,
        description: String,
    },
    /// A context compaction that the agent reports. The summary replaces the stored one when
    /// `replace` is set, and chunks append to what is stored otherwise.
    Compaction(Compaction),
    /// The message that the user is likely to send next.
    Suggestion(Option<String>),
    /// What a session reports about a child session in which a subagent works.
    Subagent(SubagentReport),
    /// A message from one session to another. `more` is set when `text` continues the message.
    Directed {
        id: String,
        sender: Option<String>,
        recipient: Option<String>,
        text: String,
        more: bool,
    },
    Ignored,
}

/// The first suggested message that consists of text only.
fn suggestion(update: &Value) -> Option<String> {
    update["suggestions"].as_array()?.iter().find_map(|entry| {
        let blocks = entry["prompt"].as_array()?.iter();
        let text: String = blocks
            .map(|block| block["text"].as_str().filter(|_| block["type"] == "text"))
            .collect::<Option<_>>()?;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    })
}

fn tool_report(update: &Value) -> Option<ToolReport> {
    let text = |key: &str| update[key].as_str().map(str::to_owned);
    let content = update["content"].as_array().map(|items| {
        items
            .iter()
            .filter_map(|item| match item["type"].as_str()? {
                "content" => Some(Content::Text(
                    item["content"]["text"].as_str().map(str::to_owned)?,
                )),
                "diff" => Some(Content::Diff {
                    path: item["path"].as_str()?.to_owned(),
                    old: match &item["oldText"] {
                        Value::Null => None,
                        text => Some(text.as_str()?.to_owned()),
                    },
                    new: item["newText"].as_str()?.to_owned(),
                }),
                "terminal" => Some(Content::Terminal(item["terminalId"].as_str()?.to_owned())),
                _ => None,
            })
            .collect()
    });
    let images = update["content"].as_array().map(|items| {
        items
            .iter()
            .filter(|item| item["type"] == "content")
            .filter_map(|item| image(&item["content"]))
            .collect()
    });
    let raw = &update["rawInput"];
    let empty = match raw {
        Value::Null => true,
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    };
    let command = match &raw["command"] {
        Value::String(line) => Some(line.clone()),
        Value::Array(words) => Some(
            words
                .iter()
                .filter_map(Value::as_str)
                .map(shell_word)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        _ => None,
    };
    let target = extract_target(update, raw);
    Some(ToolReport {
        id: text("toolCallId")?,
        title: text("title"),
        status: text("status"),
        kind: text("kind"),
        content,
        images,
        input: (!empty).then(|| serde_json::to_string_pretty(raw).unwrap_or_default()),
        command: command.filter(|line| !line.trim().is_empty()),
        target,
    })
}

/// Extracts a concise display target (path[:line[-end]], pattern, query, or URL) from ACP
/// `locations` or `rawInput` so bare tool names like `read` stay informative.
fn extract_target(update: &Value, raw: &Value) -> Option<String> {
    if let Some(loc) = update["locations"].as_array().and_then(|l| l.first())
        && let Some(path) = loc["path"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return Some(match loc["line"].as_u64().filter(|n| *n > 0) {
            Some(line) => format!("{path}:{line}"),
            None => path.to_owned(),
        });
    }
    let str_field = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| raw[*k].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    if let Some(path) = str_field(&["path", "file_path", "filePath", "file", "target"]) {
        let start = raw["offset"]
            .as_u64()
            .or_else(|| raw["start_line"].as_u64())
            .or_else(|| raw["startLine"].as_u64())
            .or_else(|| raw["line"].as_u64())
            .filter(|n| *n > 0);
        let end = raw["end_line"]
            .as_u64()
            .or_else(|| raw["endLine"].as_u64())
            .filter(|n| *n > 0)
            .or_else(|| {
                let s = start?;
                let limit = raw["limit"].as_u64().filter(|n| *n > 1)?;
                Some(s.saturating_add(limit - 1))
            });
        return Some(match (start, end) {
            (Some(s), Some(e)) if e > s => format!("{path}:{s}-{e}"),
            (Some(s), _) => format!("{path}:{s}"),
            _ => path.to_owned(),
        });
    }
    if let Some(query) = str_field(&["pattern", "query", "search", "regex", "url"]) {
        return Some(query.to_owned());
    }
    if let Some(subject) = str_field(&["title", "subject", "task", "content"]) {
        return Some(match str_field(&["action"]) {
            Some(action) => format!("{action} · {subject}"),
            None => subject.to_owned(),
        });
    }
    if let Some(action) = str_field(&["action"]) {
        if let Some(id) = raw["id"]
            .as_u64()
            .map(|n| format!("#{n}"))
            .or_else(|| raw["id"].as_str().map(str::to_owned))
        {
            return Some(match str_field(&["status"]) {
                Some(status) => format!("{action} {id} → {status}"),
                None => format!("{action} {id}"),
            });
        }
        return Some(action.to_owned());
    }
    None
}

fn commands(value: &Value) -> Vec<AgentCommand> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .filter_map(|item| {
            let name = item["name"].as_str()?.trim().trim_start_matches('/');
            (!name.is_empty()).then(|| AgentCommand {
                name: name.to_owned(),
                description: item["description"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

/// Reads the `update` of a `session/update` notification.
fn subagent_report(update: &Value) -> Option<SubagentReport> {
    let text = |key: &str| {
        let value = update.get(key)?;
        Some(value.as_str().map(str::to_owned))
    };
    let work = update.get("state").map(|state| {
        let status = match (state["state"].as_str(), state["stopReason"].as_str()) {
            (Some("running"), _) => "in_progress",
            (Some("requires_action"), _) => "pending",
            (Some("idle"), Some("end_turn")) => "completed",
            (Some("idle"), Some("cancelled")) => "cancelled",
            (Some("idle"), Some("error" | "refusal" | "max_tokens" | "max_turn_requests")) => {
                "failed"
            }
            _ => "unknown",
        };
        let error = state["error"]["message"].as_str().map(str::to_owned);
        (status, error)
    });
    Some(SubagentReport {
        session: update["sessionId"].as_str()?.to_owned(),
        title: text("title"),
        description: text("description"),
        cwd: text("cwd"),
        cancel: update
            .get("capabilities")
            .map(|capabilities| capabilities["cancel"].is_object()),
        work,
    })
}

/// A message between sessions. An update that does not change the text is left out.
fn directed(update: &Value, more: bool) -> Option<Update> {
    let content = update.get("content")?;
    let parts = content
        .as_array()
        .map_or(std::slice::from_ref(content), Vec::as_slice);
    let texts: Vec<&str> = parts
        .iter()
        .filter_map(|part| part["text"].as_str())
        .collect();
    Some(Update::Directed {
        id: update["messageId"].as_str()?.to_owned(),
        sender: update["senderSessionId"].as_str().map(str::to_owned),
        recipient: update["recipientSessionId"].as_str().map(str::to_owned),
        text: texts.join("\n"),
        more,
    })
}

fn plan_entries(entries: &Value) -> Vec<PlanEntry> {
    entries
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    Some(PlanEntry {
                        text: entry["content"].as_str()?.to_owned(),
                        status: entry["status"].as_str().unwrap_or("pending").to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn plan_update(update: &Value) -> Option<Update> {
    let plan = &update["plan"];
    let id = plan["planId"].as_str()?.to_owned();
    let (entries, content) = match plan["type"].as_str()? {
        "items" => (plan_entries(&plan["entries"]), None),
        "markdown" => (Vec::new(), Some(plan["content"].as_str()?.to_owned())),
        _ => return None,
    };
    Some(Update::PlanUpdate(PlanUpdate {
        id,
        entries,
        content,
    }))
}

pub fn update(update: &Value) -> Update {
    let chunk = || {
        let text = update["content"]["text"].as_str()?;
        Some((
            update["messageId"].as_str().map(str::to_owned),
            text.to_owned(),
        ))
    };
    match update["sessionUpdate"].as_str() {
        Some("agent_message_chunk") => match chunk() {
            Some((id, text)) => Update::Message { id, text },
            None => image(&update["content"]).map_or(Update::Ignored, Update::Image),
        },
        Some("user_message_chunk") => match chunk() {
            Some((id, text)) => Update::UserMessage { id, text },
            None => image(&update["content"]).map_or(Update::Ignored, Update::UserImage),
        },
        Some("agent_thought_chunk") => {
            chunk().map_or(Update::Ignored, |(id, text)| Update::Thought { id, text })
        }
        Some("tool_call" | "tool_call_update") => {
            tool_report(update).map_or(Update::Ignored, Update::Tool)
        }
        Some("plan") => Update::Plan(plan_entries(&update["entries"])),
        Some("plan_update") => plan_update(update).unwrap_or(Update::Ignored),
        Some("plan_removed") => update["planId"]
            .as_str()
            .map_or(Update::Ignored, |id| Update::PlanRemoved(id.to_owned())),
        Some("subagent_update") => {
            subagent_report(update).map_or(Update::Ignored, Update::Subagent)
        }
        Some("session_message") => directed(update, false).unwrap_or(Update::Ignored),
        Some("session_message_chunk") => directed(update, true).unwrap_or(Update::Ignored),
        Some("config_option_update") => Update::Options(config_options(&update["configOptions"])),
        Some("available_commands_update") => {
            Update::Commands(commands(&update["availableCommands"]))
        }
        Some("usage_update") => match (update["used"].as_u64(), update["size"].as_u64()) {
            (Some(used), Some(size)) if size > 0 => Update::Usage { used, size },
            _ => Update::Ignored,
        },
        Some("session_info_update") => session_title(update).map_or(Update::Ignored, Update::Title),
        Some("notice") => notice_update(update),
        Some("compaction_update") => compaction_update(update).unwrap_or(Update::Ignored),
        Some("compaction_summary_chunk") => compaction_chunk(update).unwrap_or(Update::Ignored),
        Some("prompt_suggestions_update") => Update::Suggestion(suggestion(update)),
        Some("current_mode_update") => update["currentModeId"]
            .as_str()
            .map_or(Update::Ignored, |id| Update::Mode(id.to_owned())),
        _ => Update::Ignored,
    }
}

/// An option of a permission request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionOption {
    pub id: String,
    pub name: String,
    pub kind: String,
}

/// The tool call and the options of a `session/request_permission` request.
pub fn permission_request(params: &Value) -> Option<(ToolReport, Vec<PermissionOption>)> {
    let tool = tool_report(&params["toolCall"])?;
    let options = params["options"]
        .as_array()?
        .iter()
        .filter_map(|option| {
            Some(PermissionOption {
                id: option["optionId"].as_str()?.to_owned(),
                name: option["name"].as_str().unwrap_or_default().to_owned(),
                kind: option["kind"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect::<Vec<_>>();
    (!options.is_empty()).then_some((tool, options))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_payloads_are_read_into_typed_values() {
        let methods = auth_methods(&json!([
            {"id": "chat-gpt", "name": "ChatGPT"},
            {"id": "login", "name": "Login", "type": "terminal", "args": ["--cli", "auth"], "env": {"B": "2", "A": "1"}},
            {"id": "key", "name": "Key", "type": "env_var"},
        ]));
        assert_eq!(methods.len(), 2);
        assert_eq!(methods[0].kind, AuthKind::Agent);
        assert_eq!(
            methods[1].kind,
            AuthKind::Terminal {
                args: vec!["--cli".into(), "auth".into()],
                env: vec![("A".into(), "1".into()), ("B".into(), "2".into())],
            }
        );

        let options = config_options(&json!([
            {"id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "b",
             "options": [{"group": "g", "name": "G", "options": [{"value": "a", "name": "A"}]}, {"value": "b", "name": "B"}]},
            {"id": "brave", "name": "Brave", "type": "boolean", "currentValue": true},
        ]));
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].values.len(), 2);
        assert_eq!(options[0].index(), Some(1));

        let modes = session_modes(&json!({
            "currentModeId": "ask",
            "availableModes": [{"id": "ask", "name": "Ask"}, {"id": "code"}],
        }))
        .unwrap();
        assert_eq!(modes.values[1], ("code".to_owned(), "code".to_owned()));
        assert!(modes.legacy_mode);

        assert_eq!(
            update(
                &json!({"sessionUpdate": "agent_message_chunk", "messageId": "m", "content": {"type": "text", "text": "Hi"}})
            ),
            Update::Message {
                id: Some("m".into()),
                text: "Hi".into()
            }
        );
        assert_eq!(
            update(&json!({
                "sessionUpdate": "notice", "severity": "warning",
                "title": "MCP server unavailable", "description": "Continuing without it."
            })),
            Update::Notice {
                severity: "warning".into(),
                title: "MCP server unavailable".into(),
                description: "Continuing without it.".into()
            }
        );
        assert_eq!(
            update(&json!({"sessionUpdate": "notice", "severity": "info", "title": "  "})),
            Update::Ignored
        );
        assert_eq!(
            update(&json!({
                "sessionUpdate": "compaction_update", "compactionId": "cmp_1", "status": "completed",
                "summary": [{"type": "text", "text": "Kept "}, {"type": "text", "text": "context"}]
            })),
            Update::Compaction(Compaction {
                id: "cmp_1".into(),
                status: "completed".into(),
                error: None,
                summary: Some("Kept context".into()),
                replace: true,
            })
        );
        assert_eq!(
            update(&json!({
                "sessionUpdate": "compaction_summary_chunk", "compactionId": "cmp_1",
                "content": {"type": "text", "text": "more"}
            })),
            Update::Compaction(Compaction {
                id: "cmp_1".into(),
                status: String::new(),
                error: None,
                summary: Some("more".into()),
                replace: false,
            })
        );
        assert_eq!(
            update(&json!({
                "sessionUpdate": "compaction_update", "compactionId": "cmp_1",
                "status": "failed", "error": "context too large", "summary": null
            })),
            Update::Compaction(Compaction {
                id: "cmp_1".into(),
                status: "failed".into(),
                error: Some(Some("context too large".into())),
                summary: Some(String::new()),
                replace: true,
            })
        );
        assert_eq!(
            update(&json!({
                "sessionUpdate": "compaction_update", "compactionId": "cmp_1", "error": null
            })),
            Update::Compaction(Compaction {
                id: "cmp_1".into(),
                status: "in_progress".into(),
                error: Some(None),
                summary: None,
                replace: true,
            })
        );
        assert_eq!(
            update(&json!({
                "sessionUpdate": "compaction_summary_chunk", "compactionId": "cmp_1",
                "content": {"type": "image", "text": "not text"}
            })),
            Update::Compaction(Compaction {
                id: "cmp_1".into(),
                status: String::new(),
                error: None,
                summary: None,
                replace: false,
            })
        );
        assert_eq!(
            update(&json!({"sessionUpdate": "compaction_update", "status": "completed"})),
            Update::Ignored
        );
        let Update::Tool(report) = update(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed",
            "content": [
                {"type": "diff", "path": "/w/a.rs", "oldText": null, "newText": "x"},
                {"type": "content", "content": {"type": "text", "text": "done"}},
                {"type": "terminal", "terminalId": "t"},
            ],
        })) else {
            panic!("expected a tool report");
        };
        assert_eq!((report.id.as_str(), report.title), ("c1", None));
        assert_eq!(report.status.as_deref(), Some("completed"));
        assert_eq!(report.content.unwrap().len(), 3);
        assert_eq!(
            update(&json!({"sessionUpdate": "usage_update"})),
            Update::Ignored
        );

        let (tool, choices) = permission_request(&json!({
            "toolCall": {"toolCallId": "c1", "title": "Run ls"},
            "options": [{"optionId": "once", "name": "Allow", "kind": "allow_once"}],
        }))
        .unwrap();
        assert_eq!(tool.title.as_deref(), Some("Run ls"));
        assert_eq!(choices[0].id, "once");

        let Update::Tool(read_loc) = update(&json!({
            "sessionUpdate": "tool_call", "toolCallId": "r1", "title": "read",
            "locations": [{"path": "/w/NOTICE", "line": 11}],
        })) else {
            panic!("expected read tool report");
        };
        assert_eq!(read_loc.target.as_deref(), Some("/w/NOTICE:11"));

        let Update::Tool(read_raw) = update(&json!({
            "sessionUpdate": "tool_call", "toolCallId": "r2", "title": "read",
            "rawInput": {"path": "/w/NOTICE", "offset": 1, "limit": 40},
        })) else {
            panic!("expected rawInput tool report");
        };
        assert_eq!(read_raw.target.as_deref(), Some("/w/NOTICE:1-40"));
    }

    #[test]
    fn identified_plan_updates() {
        let items = update(&json!({
            "sessionUpdate": "plan_update",
            "plan": {"type": "items", "planId": "codex-structured-plan",
                     "entries": [{"content": "Read code", "priority": "medium", "status": "completed"}]}
        }));
        assert_eq!(
            items,
            Update::PlanUpdate(PlanUpdate {
                id: "codex-structured-plan".into(),
                entries: vec![PlanEntry {
                    text: "Read code".into(),
                    status: "completed".into(),
                }],
                content: None,
            })
        );

        let markdown = update(&json!({
            "sessionUpdate": "plan_update",
            "plan": {"type": "markdown", "planId": "item-1", "content": "# Plan\n\n1. Read."}
        }));
        assert_eq!(
            markdown,
            Update::PlanUpdate(PlanUpdate {
                id: "item-1".into(),
                entries: Vec::new(),
                content: Some("# Plan\n\n1. Read.".into()),
            })
        );

        assert_eq!(
            update(&json!({"sessionUpdate": "plan_removed", "planId": "item-1"})),
            Update::PlanRemoved("item-1".into())
        );
        assert_eq!(
            update(&json!({"sessionUpdate": "plan_removed"})),
            Update::Ignored
        );
        assert_eq!(
            update(
                &json!({"sessionUpdate": "plan_update", "plan": {"type": "items", "entries": []}})
            ),
            Update::Ignored
        );
        assert_eq!(
            update(
                &json!({"sessionUpdate": "plan_update", "plan": {"type": "markdown", "planId": "x"}})
            ),
            Update::Ignored
        );
    }
}
