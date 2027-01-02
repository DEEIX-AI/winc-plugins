//! Requests to Winc: the active document, files, changes, terminals and diffs.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use serde_json::{Value, json};
use winc_plugin::{Cancel, Host, RpcError};

use crate::remote;
use crate::state::Workspace;

/// The page in the panel and the one in an editor tab. One of them shows the chats.
const PANEL: &str = "agent";
pub const TAB: &str = "agent-tab";
static IN_TAB: AtomicBool = AtomicBool::new(false);
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long a request that waits for a program to end may take.
const WAIT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// A failed request.
#[derive(Debug)]
pub struct Failure {
    pub code: i32,
    pub message: String,
}

impl Failure {
    /// A failure of the plugin itself.
    pub fn new(message: String) -> Self {
        Self { code: 0, message }
    }
}

/// The code of a refused write to a file that no longer holds the text of the last write.
pub const CHANGED: i32 = -32002;

fn failure(host: &Host, error: RpcError) -> Failure {
    let value = error.to_value(host.messages());
    Failure {
        code: error.code(),
        message: value["message"].as_str().unwrap_or_default().to_owned(),
    }
}

fn call(
    host: &Host,
    method: &str,
    params: Value,
    timeout: Duration,
    cancel: &Cancel,
) -> Result<Value, Failure> {
    host.request(method, params, timeout, cancel)
        .map_err(|error| failure(host, error))
}

/// A place in a document. Lines and columns start at 1, columns count Unicode scalar values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

/// The active text document as `winc/getEditor` describes it.
pub struct Editor {
    /// The SSH host that holds the document, `None` for this machine.
    pub host: Option<String>,
    pub path: Option<String>,
    pub selection: Option<(Position, Position)>,
}

fn position(value: &Value) -> Option<Position> {
    Some(Position {
        line: value["line"].as_u64()? as usize,
        column: value["column"].as_u64()? as usize,
    })
}

/// `winc/getEditor`. `None` when no text document is open.
pub fn get_editor(host: &Host, cancel: &Cancel) -> Result<Option<Editor>, Failure> {
    let reply = call(
        host,
        "winc/getEditor",
        json!({"text": false}),
        TIMEOUT,
        cancel,
    )?;
    if reply.is_null() {
        return Ok(None);
    }
    let selection = reply["selections"]
        .get(0)
        .and_then(|s| Some((position(&s["start"])?, position(&s["end"])?)));
    let path = reply["path"].as_str().or_else(|| {
        // A file on an SSH host is named by its host and path.
        reply["remote"]["path"].as_str()
    });
    Ok(Some(Editor {
        host: reply["remote"]["host"].as_str().map(str::to_owned),
        path: path.map(str::to_owned),
        selection,
    }))
}

/// The active text document with its text and every selection, primary first.
pub struct Document {
    pub id: u64,
    pub name: String,
    /// The SSH target as Winc shows it, `None` for a document on this machine.
    pub host: Option<String>,
    /// The path on the machine that holds the document, `None` for an unsaved document.
    pub path: Option<String>,
    pub language: String,
    pub selections: Vec<(Position, Position)>,
    pub text: String,
}

/// `winc/getEditor` with the text of the document. `None` when no text document is open.
pub fn get_document(host: &Host, cancel: &Cancel) -> Result<Option<Document>, Failure> {
    let reply = call(host, "winc/getEditor", json!({}), TIMEOUT, cancel)?;
    if reply.is_null() {
        return Ok(None);
    }
    let selections = reply["selections"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|s| Some((position(&s["start"])?, position(&s["end"])?)))
        .collect();
    let remote = &reply["remote"];
    Ok(Some(Document {
        id: reply["document"].as_u64().unwrap_or_default(),
        name: reply["name"].as_str().unwrap_or_default().to_owned(),
        host: remote["host"].as_str().map(str::to_owned),
        path: reply["path"]
            .as_str()
            .or_else(|| remote["path"].as_str())
            .map(str::to_owned),
        language: reply["language"].as_str().unwrap_or_default().to_owned(),
        selections,
        text: reply["text"].as_str().unwrap_or_default().to_owned(),
    }))
}

/// The fields that name `path` in the folder `place`, with `extra` added.
fn file_params(place: &Workspace, path: &str, extra: Value) -> Value {
    let mut params = place.place(path);
    if let (Some(fields), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
        fields.extend(
            extra
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
    }
    params
}

/// Checks on the host that `path` lies in the folder `place`. Winc checks a folder on this machine.
fn check_remote(place: &Workspace, path: &str, write: bool) -> Result<(), Failure> {
    let Some(host) = &place.host else {
        return Ok(());
    };
    match remote::inside(host, &place.path, path, write) {
        Ok(true) => Ok(()),
        Ok(false) if write => Err(Failure::new(
            "The file is outside the workspace folder or in .git.".to_owned(),
        )),
        Ok(false) => Err(Failure::new(
            "The file is outside the workspace folder.".to_owned(),
        )),
        Err(error) => Err(Failure::new(error)),
    }
}

/// `winc/readFile` of a file in the folder `place`. With `unsaved` the text of an open document
/// is read in place of the file. `None` when the file is not text.
pub fn read_file(
    host: &Host,
    cancel: &Cancel,
    place: &Workspace,
    (path, unsaved): (&str, bool),
) -> Result<Option<String>, Failure> {
    check_remote(place, path, false)?;
    let params = file_params(place, path, json!({"unsaved": unsaved}));
    let reply = call(host, "winc/readFile", params, TIMEOUT, cancel)?;
    Ok(reply["text"].as_str().map(str::to_owned))
}

/// `winc/readFile` of a file in the folder `place`: its content as base64. `None` when Winc
/// replies with text, which no image file is.
pub fn read_base64(
    host: &Host,
    cancel: &Cancel,
    place: &Workspace,
    path: &str,
) -> Result<Option<String>, Failure> {
    let params = file_params(place, path, json!({}));
    let reply = call(host, "winc/readFile", params, TIMEOUT, cancel)?;
    Ok(reply["base64"].as_str().map(str::to_owned))
}

/// `winc/openFile` of a file in the folder `place`, in the text editor when `line` is given.
/// Lines start at 1.
pub fn open_file(host: &Host, place: &Workspace, path: &str, line: Option<u32>) {
    let extra = line.map_or(json!({}), |line| json!({"line": line, "view": "text"}));
    host.notify("winc/openFile", file_params(place, path, extra));
}

/// `winc/writeFile`: the text goes into the editor buffer and the file is saved.
pub fn write_file(
    host: &Host,
    cancel: &Cancel,
    place: &Workspace,
    path: &str,
    text: &str,
) -> Result<(), Failure> {
    check_remote(place, path, true)?;
    let params = file_params(place, path, json!({"text": text}));
    call(host, "winc/writeFile", params, TIMEOUT, cancel).map(|_| ())
}

/// A file the plugin wrote that is not yet kept or rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub created: bool,
}

/// `winc/listChanges`.
pub fn list_changes(host: &Host, cancel: &Cancel) -> Result<Vec<Change>, Failure> {
    let reply = call(host, "winc/listChanges", json!({}), TIMEOUT, cancel)?;
    let list = reply["changes"].as_array().map(Vec::as_slice);
    Ok(list
        .unwrap_or_default()
        .iter()
        .filter_map(|item| {
            Some(Change {
                path: item["path"].as_str()?.to_owned(),
                created: item["created"].as_bool().unwrap_or_default(),
            })
        })
        .collect())
}

/// `winc/getBaseline`: the text of the file before the first write, `None` when the file did not
/// exist.
pub fn baseline(
    host: &Host,
    cancel: &Cancel,
    place: &Workspace,
    path: &str,
) -> Result<Option<String>, Failure> {
    let params = file_params(place, path, json!({}));
    let reply = call(host, "winc/getBaseline", params, TIMEOUT, cancel)?;
    Ok(reply["text"].as_str().map(str::to_owned))
}

fn paths_params(paths: Option<&[String]>) -> Value {
    match paths {
        Some(paths) => json!({"paths": paths}),
        None => json!({}),
    }
}

/// `winc/keepChanges` of `paths`, of all files when `None`.
pub fn keep_changes(host: &Host, cancel: &Cancel, paths: Option<&[String]>) -> Result<(), Failure> {
    let params = paths_params(paths);
    call(host, "winc/keepChanges", params, TIMEOUT, cancel).map(|_| ())
}

/// `winc/rejectChanges` of `paths`, of all files when `None`.
pub fn reject_changes(
    host: &Host,
    cancel: &Cancel,
    paths: Option<&[String]>,
) -> Result<(), Failure> {
    let params = paths_params(paths);
    call(host, "winc/rejectChanges", params, TIMEOUT, cancel).map(|_| ())
}

/// A program to run in a Winc terminal.
pub struct Launch<'a> {
    pub argv: &'a [String],
    pub cwd: &'a str,
    pub env: &'a [(String, String)],
    pub title: &'a str,
    pub show: bool,
}

/// `winc/openTerminal`. The result is the id of the terminal.
pub fn open_terminal(host: &Host, cancel: &Cancel, launch: &Launch) -> Result<u64, Failure> {
    let env: serde_json::Map<String, Value> = launch
        .env
        .iter()
        .map(|(name, value)| (name.clone(), json!(value)))
        .collect();
    let params = json!({
        "argv": launch.argv,
        "cwd": {"path": launch.cwd},
        "env": env,
        "title": launch.title,
        "show": launch.show,
    });
    let reply = call(host, "winc/openTerminal", params, TIMEOUT, cancel)?;
    reply["id"]
        .as_u64()
        .ok_or_else(|| Failure::new("Winc did not return a terminal id.".to_owned()))
}

/// The text of a terminal and how its program ended.
pub struct Snapshot {
    pub output: String,
    pub truncated: bool,
    /// `None` while the program runs, else its exit code when it has one.
    pub exit: Option<Option<i32>>,
}

fn code_of(value: &Value) -> Option<i32> {
    value["code"].as_i64().and_then(|n| i32::try_from(n).ok())
}

/// `winc/terminalOutput` with at most `limit` bytes from the end.
pub fn terminal_output(
    host: &Host,
    cancel: &Cancel,
    id: u64,
    limit: Option<usize>,
) -> Result<Snapshot, Failure> {
    let mut params = json!({"id": id});
    if let Some(limit) = limit {
        params["limit"] = json!(limit);
    }
    let reply = call(host, "winc/terminalOutput", params, TIMEOUT, cancel)?;
    Ok(Snapshot {
        output: reply["output"].as_str().unwrap_or_default().to_owned(),
        truncated: reply["truncated"].as_bool().unwrap_or_default(),
        exit: reply
            .get("exitStatus")
            .filter(|status| status.is_object())
            .map(code_of),
    })
}

/// `winc/waitTerminal`. The result is the exit code when the program has one.
pub fn wait_terminal(host: &Host, cancel: &Cancel, id: u64) -> Result<Option<i32>, Failure> {
    let reply = call(host, "winc/waitTerminal", json!({"id": id}), WAIT, cancel)?;
    Ok(code_of(&reply))
}

/// `winc/killTerminal`.
pub fn kill_terminal(host: &Host, cancel: &Cancel, id: u64) -> Result<(), Failure> {
    call(
        host,
        "winc/killTerminal",
        json!({"id": id}),
        TIMEOUT,
        cancel,
    )
    .map(|_| ())
}

/// `winc/releaseTerminal`.
pub fn release_terminal(host: &Host, cancel: &Cancel, id: u64) -> Result<(), Failure> {
    call(
        host,
        "winc/releaseTerminal",
        json!({"id": id}),
        TIMEOUT,
        cancel,
    )
    .map(|_| ())
}

/// A running terminal of the window that the plugin did not open.
pub struct OpenTerminal {
    pub tab: u64,
    title: String,
    active: bool,
    process: Option<String>,
}

/// `winc/listTerminals` without the terminals of the agent.
pub fn list_terminals(host: &Host, cancel: &Cancel) -> Result<Vec<OpenTerminal>, Failure> {
    let reply = call(host, "winc/listTerminals", json!({}), TIMEOUT, cancel)?;
    let list = reply["terminals"].as_array().map(Vec::as_slice);
    Ok(list
        .unwrap_or_default()
        .iter()
        .filter(|item| item["id"].is_null())
        .filter_map(|item| {
            Some(OpenTerminal {
                tab: item["tab"].as_u64()?,
                title: item["title"].as_str()?.to_owned(),
                active: item["active"].as_bool().unwrap_or_default(),
                process: item["process"].as_str().map(str::to_owned),
            })
        })
        .collect())
}

/// `winc/showPick` of options with a label and a detail. The result is the index of the chosen one,
/// `None` when the user cancels.
pub fn show_pick(
    host: &Host,
    cancel: &Cancel,
    title: &str,
    items: &[(String, Option<String>)],
    selected: Option<usize>,
) -> Result<Option<usize>, Failure> {
    let items: Vec<Value> = (items.iter())
        .map(|(label, detail)| json!({"label": label, "detail": detail}))
        .collect();
    let params = json!({"title": title, "items": items, "selected": selected});
    let reply = call(host, "winc/showPick", params, WAIT, cancel)?;
    Ok(reply["index"].as_u64().map(|at| at as usize))
}

/// Asks for one of the open terminals. The result is its index, `None` when the user cancels.
pub fn pick_terminal(
    host: &Host,
    cancel: &Cancel,
    title: &str,
    list: &[OpenTerminal],
) -> Result<Option<usize>, Failure> {
    let items: Vec<_> = list
        .iter()
        .map(|terminal| {
            let process = terminal.process.clone();
            let detail = process.filter(|process| *process != terminal.title);
            (terminal.title.clone(), detail)
        })
        .collect();
    let selected = list.iter().position(|terminal| terminal.active);
    show_pick(host, cancel, title, &items, selected)
}

/// `winc/pasteTerminalText`: the text appears in the terminal `tab`, which comes to the front.
pub fn paste_text(host: &Host, cancel: &Cancel, tab: u64, text: &str) -> Result<(), Failure> {
    let params = json!({"tab": tab, "text": text, "show": true});
    call(host, "winc/pasteTerminalText", params, TIMEOUT, cancel).map(|_| ())
}

/// `winc/showDiff` between two texts of a file. Winc names the left side, and takes the language
/// from the file name on the right.
pub fn show_diff(
    host: &Host,
    cancel: &Cancel,
    (id, title): (&str, &str),
    name: &str,
    (left, right): (&str, &str),
) -> Result<(), Failure> {
    let params = json!({
        "id": id,
        "title": title,
        "left": {"text": left},
        "right": {"title": name, "text": right},
    });
    call(host, "winc/showDiff", params, TIMEOUT, cancel).map(|_| ())
}

/// Whether the page in the editor tab shows the chats.
pub fn in_tab() -> bool {
    IN_TAB.load(Relaxed)
}

pub fn set_in_tab(tab: bool) {
    IN_TAB.store(tab, Relaxed);
}

fn page_of(tab: bool) -> &'static str {
    if tab { TAB } else { PANEL }
}

/// The page that shows the chats.
pub fn page() -> &'static str {
    page_of(in_tab())
}

/// `winc/showPage` of the page in the editor tab or the one in the panel.
pub fn show_page(host: &Host, cancel: &Cancel, tab: bool) -> Result<(), Failure> {
    let params = json!({"page": page_of(tab), "focus": true});
    call(host, "winc/showPage", params, TIMEOUT, cancel).map(|_| ())
}

/// `winc/openFolder` of the folder at `place`, in this window or in a new one.
pub fn open_folder(
    host: &Host,
    cancel: &Cancel,
    mut place: Value,
    new_window: bool,
) -> Result<(), Failure> {
    place["newWindow"] = json!(new_window);
    call(host, "winc/openFolder", place, TIMEOUT, cancel).map(|_| ())
}

/// `winc/render` of the page that does not show the chats.
pub fn render_other(host: &Host, nodes: Value) {
    let page = page_of(!in_tab());
    host.notify("winc/render", json!({"page": page, "nodes": nodes}));
}

/// `winc/render` of the whole page.
pub fn render(host: &Host, nodes: Value) {
    host.notify("winc/render", json!({"page": page(), "nodes": nodes}));
}

/// The same with the entry `id` in the menu of selected text.
pub fn render_with_menu(host: &Host, nodes: Value, (id, text): (&str, &str)) {
    let menu = json!([{"id": id, "text": text}]);
    host.notify(
        "winc/render",
        json!({"page": page(), "nodes": nodes, "selectionMenu": menu}),
    );
}

/// `winc/update` of the node `id`.
pub fn update(host: &Host, id: &str, node: Value) {
    host.notify(
        "winc/update",
        json!({"page": page(), "id": id, "node": node}),
    );
}

/// `winc/setInput` of the input box.
pub fn set_input(host: &Host, id: &str, value: &str) {
    host.notify(
        "winc/setInput",
        json!({"page": page(), "id": id, "value": value}),
    );
}

/// The same with `value` at the caret instead of a selection, when Winc takes `insert`. Winc reports
/// the new text in `winc/input`.
pub fn insert_input(host: &Host, id: &str, value: &str) {
    host.notify(
        "winc/setInput",
        json!({"page": page(), "id": id, "value": value, "insert": true}),
    );
}

/// The revisions of the capabilities of Winc that add features the page uses.
pub const REV_CLICK: u64 = 35;
pub const REV_KEYS: u64 = 36;
pub const REV_IMAGES: u64 = 37;
pub const REV_SELECTION: u64 = 48;

/// Whether the capabilities that Winc reported at `winc/initialize` have at least `revision`.
pub fn supports(host: &Host, revision: u64) -> bool {
    host.init().capabilities()["revision"]
        .as_u64()
        .is_some_and(|reported| reported >= revision)
}

/// Whether Winc answers the request `method`.
pub fn answers(host: &Host, method: &str) -> bool {
    host.init().capabilities()["requests"]
        .as_array()
        .is_some_and(|known| known.iter().any(|name| name == method))
}

/// Whether the `list` of the capabilities, such as `fields`, has `field` for `name`.
pub fn lists(host: &Host, list: &str, name: &str, field: &str) -> bool {
    host.init().capabilities()[list][name]
        .as_array()
        .is_some_and(|fields| fields.iter().any(|known| known == field))
}

/// `winc/reveal`: scrolls the node `id` into view without waiting for the answer.
pub fn reveal(host: &Host, id: &str) {
    host.request_then("winc/reveal", json!({"page": page(), "id": id}), |_, _| {});
}

/// The same with the node at the top of the page.
pub fn reveal_top(host: &Host, id: &str) {
    let params = json!({"page": page(), "id": id, "place": "top"});
    host.request_then("winc/reveal", params, |_, _| {});
}

/// `winc/focus` of the input box, with the caret at the end.
pub fn focus_input(host: &Host, cancel: &Cancel, id: &str) -> Result<(), Failure> {
    let params = json!({"page": page(), "id": id, "at": "end"});
    call(host, "winc/focus", params, TIMEOUT, cancel).map(|_| ())
}

/// `winc/showInput`: a dialog with one text field that holds `value`. `None` when the user cancels.
pub fn show_input(
    host: &Host,
    cancel: &Cancel,
    (title, placeholder): (&str, &str),
    value: &str,
) -> Result<Option<String>, Failure> {
    let params = json!({"title": title, "value": value, "placeholder": placeholder});
    let reply = call(host, "winc/showInput", params, WAIT, cancel)?;
    Ok(reply["value"].as_str().map(str::to_owned))
}

/// `winc/chooseFile`: the system dialog for choosing existing files. The paths are empty when the
/// user cancels.
pub fn choose_file(
    host: &Host,
    cancel: &Cancel,
    title: &str,
    (extensions, multiple): (&[&str], bool),
) -> Result<Vec<String>, Failure> {
    let params = json!({"title": title, "extensions": extensions, "multiple": multiple});
    let reply = call(host, "winc/chooseFile", params, WAIT, cancel)?;
    Ok(reply["paths"]
        .as_array()
        .map(|paths| {
            paths
                .iter()
                .filter_map(|path| path.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

/// `winc/putImage`: stores an image under `key`. `data` is base64.
pub fn put_image(host: &Host, key: &str, mime: &str, data: &str) {
    host.notify(
        "winc/putImage",
        json!({"key": key, "mime": mime, "data": data}),
    );
}

/// `winc/putImage` with no data: drops the image stored under `key`.
pub fn drop_image(host: &Host, key: &str) {
    host.notify("winc/putImage", json!({"key": key, "data": null}));
}

/// `winc/setStatus`: the item `id` in the status bar. `None` removes it.
pub fn set_status(host: &Host, id: &str, text: Option<&str>) {
    host.notify("winc/setStatus", json!({"id": id, "text": text}));
}

/// `winc/notify`: a notice of Winc.
pub fn notify(host: &Host, message: &str, error: bool) {
    let mut params = json!({"message": message});
    if error {
        params["level"] = json!("error");
    }
    host.notify("winc/notify", params);
}
