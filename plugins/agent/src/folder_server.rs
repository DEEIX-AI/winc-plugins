//! The MCP server for the open folder. The agent starts this program again as a proxy, which
//! passes the messages on to the running plugin. On another machine a shell script is the proxy. Its
//! named pipes lead to a script that the plugin keeps running there, which carries the messages of
//! all proxies. All tools only read.

use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use winc_plugin::Cancel;

use crate::acp::{INVALID_PARAMS, METHOD_NOT_FOUND};
use crate::mcp::{Kind, Server, VERSION};
use crate::remote;
use crate::review;
use crate::state::{Ctx, Workspace};
use crate::winc::{self, Position};

pub const NAME: &str = "winc";
/// The argument that makes the program the proxy.
pub const PROXY: &str = "--mcp";
const PORT: &str = "WINC_AGENT_PORT";
const TOKEN: &str = "WINC_AGENT_TOKEN";
/// The time a client has to send its token.
const HELLO_WAIT: Duration = Duration::from_secs(5);
/// What an agent reads about the server when it connects.
const INSTRUCTIONS: &str = "\
This server connects you to the Winc editor. It only reads.

The working directory of the session is one of the folders that can be open in the window. A file, \
definition or document that you cannot find there may be in another one. Call \
list_workspace_folders before you conclude that it does not exist, and read the returned paths \
with your own tools. Entries written as host:path or marked as on the computer of the user are on \
another machine.

get_active_editor, read_file and list_changes cover only the working directory of the session. Use \
get_active_editor when the user refers to the current document or selection, read_file when \
changes that are not saved yet matter, and list_changes for edits of agents that the user has not \
kept or rejected.";
/// The longest wait for the script that listens on another machine, with the time to connect.
const LISTEN_WAIT: Duration = Duration::from_secs(15);
/// The start of the lines that the listening script prints.
const MARK: &str = "@@WINC@@ ";
/// Listens in a new folder with the name `$n`, which only the user can open, until its input ends.
/// It prints a line for each message of a proxy, with the process id of the proxy before the
/// message, and a line with the id alone when the proxy leaves. The input has the replies in the
/// same form. The line in `lock` belongs to the process that prints. The folder stays when another
/// script took it over.
const LISTEN: &str = r#"trap '' PIPE
finish() { for f in "$d"/*.pid; do [ -f "$f" ] && kill "$(cat "$f")"; done; rm -rf "$d"; }
for d in "/tmp/$n" "$HOME/.cache/$n"; do
  finish
  mkdir -p "${d%/*}"
  mkdir -m 700 "$d" && mkfifo "$d/new" "$d/lock" && break
done 2>/dev/null
echo $$ >"$d/id" || exit 1
exec 3<&0 4<>"$d/new" 6<>"$d/lock"
echo >&6
say() { read -r _ <&6; printf '%s\n' "$m$1"; echo >&6; }
echo
say ready
while read -r i <&4; do
  {
    exec 7<>"$d/$i.out"
    while IFS= read -r l; do say "$i $l"; done
    rm -f "$d/$i.in" "$d/$i.out" "$d/$i.pid"
    say "$i"
  } <"$d/$i.in" &
  echo $! >"$d/$i.pid"
done 3<&- &
w=$!
while IFS= read -r l <&3; do
  f=$d/${l%% *}.out
  [ ! -p "$f" ] || printf '%s\n' "${l#* }" >"$f"
done
kill "$w"
[ "$(cat "$d/id")" != $$ ] || finish"#;
/// The proxy for the listening script whose folder has the name `$1`. It ends when one side leaves
/// or nobody answers.
const CLIENT: &str = r#"for d in "/tmp/$1" "$HOME/.cache/$1"; do [ -p "$d/new" ] && break; done
i=$$
rm -f "$d/$i.in" "$d/$i.out"
mkfifo "$d/$i.in" "$d/$i.out" || exit 1
{ sleep 30; kill "$i"; } >/dev/null 2>&1 &
w=$!
exec 3<&0
echo "$i" >"$d/new"
exec 4>"$d/$i.in" 5<"$d/$i.out"
kill "$w"
cat <&3 >&4 5<&- &
w=$!
exec 3<&- 4>&-
cat <&5
kill "$w" 2>/dev/null
exit 0"#;
/// The most bytes of text in a result.
const MAX_RESULT: usize = 64 * 1024;

/// Passes messages between the agent and the plugin until one of them leaves.
pub fn proxy() -> io::Result<()> {
    let missing = || io::Error::other("The plugin starts this program.");
    let variable = |name| std::env::var(name).map_err(|_| missing());
    let port: u16 = variable(PORT)?.parse().map_err(|_| missing())?;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.write_all(format!("{}\n", variable(TOKEN)?).as_bytes())?;
    let mut sender = stream.try_clone()?;
    thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut sender);
        let _ = sender.shutdown(Shutdown::Write);
    });
    let mut out = io::stdout().lock();
    for line in BufReader::new(stream).split(b'\n') {
        let mut line = line?;
        line.push(b'\n');
        out.write_all(&line)?;
        out.flush()?;
    }
    Ok(())
}

/// A text that other programs cannot guess.
fn secret() -> String {
    let random = RandomState::new();
    (0..4u8)
        .map(|part| format!("{:016x}", random.hash_one(part)))
        .collect()
}

/// The name of the folder of the listening script on another machine.
fn meeting_place() -> &'static str {
    static PLACE: OnceLock<String> = OnceLock::new();
    PLACE.get_or_init(|| format!("winc-agent-{}", secret()))
}

/// The listening scripts by host.
static LISTENING: Mutex<BTreeMap<String, Child>> = Mutex::new(BTreeMap::new());

/// Starts the listening script on `host` unless it runs, and waits until it is ready.
pub fn listen(ctx: &Ctx, host: &str) {
    let mut listening = LISTENING.lock().unwrap_or_else(PoisonError::into_inner);
    if (listening.get_mut(host)).is_some_and(|child| matches!(child.try_wait(), Ok(None))) {
        return;
    }
    let script = format!("n={} m='{MARK}'\n{LISTEN}", meeting_place());
    let Ok(mut child) = remote::start(host, &script) else {
        return;
    };
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return;
    };
    listening.insert(host.to_owned(), child);
    let (ready, wait) = channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let input = Arc::new(Mutex::new(input));
        let mut proxies: HashMap<String, Sender<String>> = HashMap::new();
        for line in BufReader::new(output).split(b'\n') {
            let Ok(line) = line else { break };
            let line = String::from_utf8_lossy(&line);
            let Some(line) = line.strip_prefix(MARK) else {
                continue;
            };
            match line.split_once(' ') {
                Some((id, message)) => {
                    let proxy = (proxies.entry(id.to_owned()))
                        .or_insert_with(|| converse(&ctx, id, input.clone()));
                    let _ = proxy.send(message.to_owned());
                }
                None if line == "ready" => {
                    let _ = ready.send(());
                }
                None => {
                    proxies.remove(line);
                }
            }
        }
    });
    let _ = wait.recv_timeout(LISTEN_WAIT);
}

/// Ends the listening script on `host`.
pub fn stop_listening(host: &str) {
    let mut listening = LISTENING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(mut child) = listening.remove(host) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Answers the messages that go to the returned channel. The replies go to `out` with the process
/// id of the proxy.
fn converse(ctx: &Ctx, id: &str, out: Arc<Mutex<ChildStdin>>) -> Sender<String> {
    let (to, messages) = channel::<String>();
    let (ctx, id) = (ctx.clone(), id.to_owned());
    thread::spawn(move || {
        for message in messages {
            let Some(reply) = reply(&ctx, message.as_bytes()) else {
                continue;
            };
            let mut out = out.lock().unwrap_or_else(PoisonError::into_inner);
            if out.write_all(format!("{id} {reply}\n").as_bytes()).is_err() {
                break;
            }
        }
    });
    to
}

/// The server as an agent in the folder `place` starts it.
pub fn entry(ctx: &Ctx, place: &Workspace) -> Option<Server> {
    if place.host.is_none() {
        return local_entry(ctx);
    }
    let args = ["-c", CLIENT, NAME, meeting_place()];
    Some(Server {
        name: NAME.to_owned(),
        kind: Kind::Program {
            command: "/bin/sh".to_owned(),
            args: args.map(str::to_owned).to_vec(),
            env: Vec::new(),
        },
    })
}

/// The server as an agent on this machine starts it. The first call opens the port.
fn local_entry(ctx: &Ctx) -> Option<Server> {
    static OPEN: OnceLock<Option<(u16, String)>> = OnceLock::new();
    let (port, token) = OPEN
        .get_or_init(|| {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
            let port = listener.local_addr().ok()?.port();
            let token = secret();
            let (ctx, wanted) = (ctx.clone(), token.clone());
            thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (ctx, wanted) = (ctx.clone(), wanted.clone());
                    thread::spawn(move || serve(&ctx, stream, &wanted));
                }
            });
            Some((port, token))
        })
        .clone()?;
    let program = std::env::current_exe().ok()?;
    Some(Server {
        name: NAME.to_owned(),
        kind: Kind::Program {
            command: program.to_string_lossy().into_owned(),
            args: vec![PROXY.to_owned()],
            env: vec![
                (PORT.to_owned(), port.to_string()),
                (TOKEN.to_owned(), token),
            ],
        },
    })
}

fn serve(ctx: &Ctx, stream: TcpStream, wanted: &str) -> Option<()> {
    stream.set_read_timeout(Some(HELLO_WAIT)).ok()?;
    let mut out = stream.try_clone().ok()?;
    let mut input = BufReader::new(stream);
    let mut token = String::new();
    let most = wanted.len() as u64 + 1;
    input.by_ref().take(most).read_line(&mut token).ok()?;
    if token.trim_end() != wanted {
        return None;
    }
    input.get_ref().set_read_timeout(None).ok()?;
    for line in input.lines() {
        if let Some(reply) = reply(ctx, line.ok()?.as_bytes()) {
            out.write_all(format!("{reply}\n").as_bytes()).ok()?;
        }
    }
    Some(())
}

/// The reply to `message`, `None` for a notification.
fn reply(ctx: &Ctx, message: &[u8]) -> Option<Value> {
    let message: Value = serde_json::from_slice(message).ok()?;
    let id = message.get("id")?;
    let mut reply = answer(ctx, &message);
    reply["jsonrpc"] = json!("2.0");
    reply["id"] = id.clone();
    Some(reply)
}

fn answer(ctx: &Ctx, message: &Value) -> Value {
    let params = &message["params"];
    let error = |code: i64, text: &str| json!({"error": {"code": code, "message": text}});
    let result = match message["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or(VERSION),
            "capabilities": {"tools": {}},
            "instructions": INSTRUCTIONS,
            "serverInfo": {"name": NAME, "version": env!("CARGO_PKG_VERSION")},
        }),
        Some("ping") => json!({}),
        Some("tools/list") => json!({"tools": tools()}),
        Some("tools/call") => {
            let arguments = &params["arguments"];
            let done = match params["name"].as_str() {
                Some("get_active_editor") => active_editor(ctx),
                Some("read_file") => read_file(ctx, arguments),
                Some("list_changes") => list_changes(ctx),
                Some("list_workspace_folders") => list_folders(ctx),
                _ => return error(INVALID_PARAMS, "Unknown tool"),
            };
            let failed = done.is_err();
            let text = done.unwrap_or_else(|text| text);
            json!({"content": [{"type": "text", "text": text}], "isError": failed})
        }
        _ => return error(METHOD_NOT_FOUND, "Method not found"),
    };
    json!({"result": result})
}

fn tools() -> Value {
    let tool = |name: &str, about: &str, properties: Value, required: Value| {
        json!({
            "name": name,
            "description": about,
            "inputSchema": {"type": "object", "properties": properties, "required": required},
            "annotations": {"readOnlyHint": true, "openWorldHint": false},
        })
    };
    json!([
        tool(
            "get_active_editor",
            "The document that is open in the Winc editor: path, language, selections and text, \
             with changes that are not saved yet. Only for a file in the working directory of the \
             session.",
            json!({}),
            json!([]),
        ),
        tool(
            "read_file",
            "Reads a text file in the working directory of the session, not in the other open \
             folders. For a document that is open in Winc the text has the changes that are not \
             saved yet.",
            json!({
                "path": {"type": "string", "description": "Absolute, or relative to the working directory"},
                "line": {"type": "integer", "minimum": 1, "description": "The first line"},
                "limit": {"type": "integer", "minimum": 1, "description": "The most lines"},
            }),
            json!(["path"]),
        ),
        tool(
            "list_changes",
            "The files in the working directory of the session that agents changed through Winc \
             and the user has not kept or rejected.",
            json!({}),
            json!([]),
        ),
        tool(
            "list_workspace_folders",
            "The folders open in the Winc window, as absolute paths, with the working directory of \
             the session marked. The files a task needs may also be in the other folders.",
            json!({}),
            json!([]),
        ),
    ])
}

/// The folder of the window.
fn folder(ctx: &Ctx) -> Result<Workspace, String> {
    let state = ctx.chats().shown();
    let place = ctx.with(state).lock().workspace.clone();
    place.ok_or_else(|| "No folder is open.".to_owned())
}

fn list_folders(ctx: &Ctx) -> Result<String, String> {
    let place = folder(ctx)?;
    let mut lines = vec![format!("{} (session working directory)", place.path)];
    lines.extend(ctx.chats().folders.iter().map(|folder| match &folder.host {
        _ if folder.host == place.host => folder.path.clone(),
        Some(host) => format!("{host}:{}", folder.path),
        None => format!("{} (on the computer of the user)", folder.path),
    }));
    Ok(lines.join("\n"))
}

/// At most [`MAX_RESULT`] bytes of `text` with a note about the rest.
fn cut(text: &str) -> String {
    if text.len() <= MAX_RESULT {
        return text.to_owned();
    }
    let shown = &text[..text.floor_char_boundary(MAX_RESULT)];
    format!("{shown}\n[Cut after {} lines]", shown.lines().count())
}

fn active_editor(ctx: &Ctx) -> Result<String, String> {
    let place = folder(ctx)?;
    let document = winc::get_document(&ctx.host, &Cancel::default())
        .map_err(|error| error.message)?
        .ok_or("No text document is open.")?;
    let path = (document.path).filter(|path| document.host == place.host && place.contains(path));
    let path =
        path.ok_or("The active document is not a file in the working directory of the session.")?;
    let at = |place: Position| format!("{}:{}", place.line, place.column);
    let selections: Vec<String> = (document.selections.iter())
        .map(|(start, end)| format!("{}-{}", at(*start), at(*end)))
        .collect();
    Ok(format!(
        "Path: {path}\nLanguage: {}\nSelections (line:column): {}\n\n{}",
        document.language,
        selections.join(", "),
        cut(&document.text),
    ))
}

fn read_file(ctx: &Ctx, arguments: &Value) -> Result<String, String> {
    let place = folder(ctx)?;
    let path = arguments["path"].as_str().ok_or("The path is missing.")?;
    let path = place.resolve(&place.join(path)).ok_or_else(|| {
        format!(
            "{path} is not in the working directory of the session. Read it with your own tools."
        )
    })?;
    let text = winc::read_file(&ctx.host, &Cancel::default(), &place, (&path, true))
        .map_err(|error| error.message)?
        .ok_or_else(|| format!("{path} is not a text file."))?;
    let line = arguments["line"].as_u64();
    Ok(cut(&crate::files::lines(
        &text,
        line,
        arguments["limit"].as_u64(),
    )))
}

fn list_changes(ctx: &Ctx) -> Result<String, String> {
    let place = folder(ctx)?;
    let list: BTreeMap<String, bool> = if place.host.is_some() {
        review::listed(ctx)
    } else {
        let list = winc::list_changes(&ctx.host, &Cancel::default());
        let list = list.map_err(|error| error.message)?.into_iter();
        list.map(|change| (change.path, change.created)).collect()
    };
    let lines: Vec<String> = (list.iter())
        .filter(|(path, _)| place.contains(path))
        .map(|(path, created)| {
            let what = if *created { "created" } else { "changed" };
            format!("{what} {path}")
        })
        .collect();
    if lines.is_empty() {
        return Ok("No changes.".to_owned());
    }
    Ok(cut(&lines.join("\n")))
}
