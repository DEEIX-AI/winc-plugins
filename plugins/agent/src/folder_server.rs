//! The MCP server for the open folder. The agent starts this program again as a proxy, which
//! passes the messages on to the running plugin. All tools only read.

use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use winc_plugin::Cancel;

use crate::acp::{INVALID_PARAMS, METHOD_NOT_FOUND};
use crate::mcp::{Kind, Server, VERSION};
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
with your own tools. Entries written as host:path are on another machine.

get_active_editor, read_file and list_changes cover only the working directory of the session. Use \
get_active_editor when the user refers to the current document or selection, read_file when \
changes that are not saved yet matter, and list_changes for edits of agents that the user has not \
kept or rejected.";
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

/// The server as an agent on this machine starts it. The first call opens the port.
pub fn entry(ctx: &Ctx) -> Option<Server> {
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
        let Ok(message) = serde_json::from_str::<Value>(&line.ok()?) else {
            continue;
        };
        let Some(id) = message.get("id") else {
            continue;
        };
        let mut reply = answer(ctx, &message);
        reply["jsonrpc"] = json!("2.0");
        reply["id"] = id.clone();
        out.write_all(format!("{reply}\n").as_bytes()).ok()?;
    }
    Some(())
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

/// The folder of the window. A folder on another machine has none.
fn folder(ctx: &Ctx) -> Result<Workspace, String> {
    let state = ctx.chats().shown();
    let place = ctx.with(state).lock().workspace.clone();
    place
        .filter(|place| place.host.is_none())
        .ok_or_else(|| "No folder of this machine is open.".to_owned())
}

fn list_folders(ctx: &Ctx) -> Result<String, String> {
    let place = folder(ctx)?;
    let mut lines = vec![format!("{} (session working directory)", place.path)];
    lines.extend(ctx.chats().folders.iter().map(|folder| match &folder.host {
        Some(host) => format!("{host}:{}", folder.path),
        None => folder.path.clone(),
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
    let path = document.path.filter(|path| place.contains(path));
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
    let list = winc::list_changes(&ctx.host, &Cancel::default()).map_err(|error| error.message)?;
    let lines: Vec<String> = (list.iter())
        .filter(|change| place.contains(&change.path))
        .map(|change| {
            let what = if change.created { "created" } else { "changed" };
            format!("{what} {}", change.path)
        })
        .collect();
    if lines.is_empty() {
        return Ok("No changes.".to_owned());
    }
    Ok(cut(&lines.join("\n")))
}
