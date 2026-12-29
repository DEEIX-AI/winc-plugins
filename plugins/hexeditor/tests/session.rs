//! Drives the plugin over its protocol the way Winc does.

use serde_json::{Value, json};
use std::fs;
use std::io::BufReader;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use winc_plugin::wire;

const PAGE: &str = "hex";
const NODE: &str = "view";
const TAB: u64 = 42;
const CARET: [u8; 3] = [255, 0, 255];
const SELECTION: [u8; 3] = [179, 215, 255];

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("winc-hexeditor-{name}-{}", std::process::id());
        let folder = Self(std::env::temp_dir().join(name));
        fs::create_dir_all(&folder.0).unwrap();
        folder
    }

    fn path(&self, file: &str) -> PathBuf {
        self.0.join(file)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Winc {
    child: Child,
    input: ChildStdin,
    messages: Receiver<Value>,
    _folder: Folder,
    file: PathBuf,
    stage: PathBuf,
    disk: Vec<u8>,
    changed: bool,
    dirty: bool,
    versions: Vec<(Option<u64>, bool)>,
    notices: Vec<Value>,
    writes: Vec<Value>,
    reads: Vec<Value>,
    pending: Vec<u8>,
    next: u64,
}

impl Drop for Winc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Winc {
    fn open(name: &str, disk: Vec<u8>) -> Self {
        Self::open_with(
            name,
            disk,
            appearance(),
            json!({"revision": 48, "limits": {"chunkBytes": 524288}}),
        )
    }

    fn open_with(name: &str, disk: Vec<u8>, appearance: Value, capabilities: Value) -> Self {
        let folder = Folder::new(name);
        let file = folder.path("sample.bin");
        fs::write(&file, &disk).unwrap();
        let stage = folder.path("frame.rgba");
        fs::write(&stage, []).unwrap();

        let mut child = Command::new(env!("CARGO_BIN_EXE_winc-hexeditor"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let (tx, messages) = channel();
        std::thread::spawn(move || {
            while let Some(message) = wire::read(&mut output) {
                if tx.send(message).is_err() {
                    return;
                }
            }
        });
        let input = child.stdin.take().unwrap();
        let mut winc = Self {
            child,
            input,
            messages,
            _folder: folder,
            file,
            stage,
            disk,
            changed: false,
            dirty: false,
            versions: Vec::new(),
            notices: Vec::new(),
            writes: Vec::new(),
            reads: Vec::new(),
            pending: Vec::new(),
            next: 0,
        };
        winc.notify(
            "winc/initialize",
            json!({
                "locale": "en-US",
                "capabilities": capabilities,
                "appearance": appearance
            }),
        );
        winc.notify(
            "winc/pageOpened",
            json!({"page": PAGE, "tab": TAB, "path": winc.file, "remote": null}),
        );
        winc.take(|message| message["method"] == json!("winc/render"));
        winc
    }

    fn focus(&mut self, id: Value) {
        self.notify("winc/focused", json!({"page": PAGE, "tab": TAB, "id": id}));
    }

    fn replace_disk(&mut self, disk: Vec<u8>) {
        self.disk = disk;
        self.changed = true;
        fs::write(&self.file, &self.disk).unwrap();
    }

    fn send(&mut self, message: &Value) {
        wire::write(&mut self.input, message).unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn handle(&mut self, message: &Value) {
        match message["method"].as_str() {
            Some("winc/readFile") => {
                let params = &message["params"];
                self.reads.push(params.clone());
                let mut answer = json!({"jsonrpc": "2.0", "id": message["id"]});
                if self.changed && self.dirty {
                    answer["error"] = json!({"code": -32011, "message": "conflict"});
                } else {
                    let offset = params["offset"].as_u64().unwrap_or(0);
                    let length = params["length"].as_u64().unwrap_or(0) as usize;
                    let start = offset.min(self.disk.len() as u64) as usize;
                    let end = start.saturating_add(length).min(self.disk.len());
                    let changed = std::mem::replace(&mut self.changed, false);
                    answer["result"] = json!({
                        "base64": wire::encode(&self.disk[start..end]),
                        "length": self.disk.len(),
                        "changed": changed
                    });
                }
                self.send(&answer);
            }
            Some("winc/writeFile") => {
                let params = &message["params"];
                self.writes.push(params.clone());
                let done = if let Some(edits) = params.get("edits").and_then(Value::as_array) {
                    let mut out = Vec::new();
                    let mut cursor = 0usize;
                    for edit in edits {
                        let offset = edit["offset"].as_u64().unwrap() as usize;
                        let length = edit["length"].as_u64().unwrap() as usize;
                        let data = wire::decode(edit["base64"].as_str().unwrap()).unwrap();
                        assert!(offset >= cursor, "{edit}");
                        assert!(offset + length <= self.disk.len(), "{edit}");
                        out.extend_from_slice(&self.disk[cursor..offset]);
                        out.extend_from_slice(&data);
                        cursor = offset + length;
                    }
                    out.extend_from_slice(&self.disk[cursor..]);
                    self.disk = out;
                    true
                } else {
                    let offset = params["offset"].as_u64().unwrap_or(0) as usize;
                    let length = params["length"].as_u64().unwrap_or(0) as usize;
                    let data = wire::decode(params["base64"].as_str().unwrap()).unwrap();
                    if offset == 0 {
                        self.pending.clear();
                    }
                    assert_eq!(self.pending.len(), offset);
                    self.pending.extend_from_slice(&data);
                    let done = offset + data.len() >= length;
                    if done {
                        self.disk = std::mem::take(&mut self.pending);
                    }
                    done
                };
                self.send(&json!({
                    "jsonrpc": "2.0", "id": message["id"], "result": {"written": done}
                }));
            }
            Some("winc/setDirty") => {
                let params = &message["params"];
                let dirty = params["dirty"].as_bool().unwrap_or(false);
                self.versions
                    .push((params.get("version").and_then(|v| v.as_u64()), dirty));
                self.dirty = dirty;
            }
            Some("winc/notify") => self.notices.push(message["params"].clone()),
            _ => {}
        }
    }

    fn take(&mut self, want: impl Fn(&Value) -> bool) -> Vec<Value> {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut out = Vec::new();
        while Instant::now() < deadline {
            let Ok(message) = self.messages.recv_timeout(Duration::from_millis(200)) else {
                continue;
            };
            self.handle(&message);
            let matched = want(&message);
            out.push(message);
            if matched {
                return out;
            }
        }
        panic!("timed out waiting for a message");
    }

    fn wait(&mut self, id: u64) -> Value {
        let is_reply =
            |message: &Value| message["id"] == json!(id) && message.get("method").is_none();
        self.take(is_reply)
            .into_iter()
            .find(is_reply)
            .expect("a reply")
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        self.wait(id)
    }

    fn frame(&mut self, events: Vec<Value>) -> Value {
        self.inline(events, 720, 480)
    }

    fn inline(&mut self, events: Vec<Value>, width: u32, height: u32) -> Value {
        self.request(
            "winc/canvasFrame",
            json!({
                "page": PAGE, "tab": TAB, "id": NODE, "width": width, "height": height,
                "scale": 1.0, "initial": true, "events": events, "format": "rgbaBase64"
            }),
        )
    }

    fn picture(&mut self, events: Vec<Value>, width: u32, height: u32, scale: f32) -> Vec<u8> {
        fs::write(&self.stage, []).unwrap();
        let reply = self.request(
            "winc/canvasFrame",
            json!({
                "page": PAGE, "tab": TAB, "id": NODE, "width": width, "height": height,
                "scale": scale, "initial": true, "events": events, "format": "rgbaFile",
                "target": {"token": 81, "path": self.stage, "remote": null}
            }),
        );
        assert!(reply.get("result").is_some(), "{reply}");
        fs::read(&self.stage).unwrap()
    }

    fn save(&mut self) -> Value {
        self.save_reply(json!({}))["result"].clone()
    }

    fn save_reply(&mut self, extra: Value) -> Value {
        let file = self.file.clone();
        let mut params = json!({
            "page": PAGE, "tab": TAB, "path": file, "remote": null,
            "version": 1, "saveToken": "1:7"
        });
        for (key, value) in extra.as_object().unwrap() {
            params[key] = value.clone();
        }
        self.request("winc/save", params)
    }

    fn last_edits(&self) -> &Value {
        &self.writes.last().expect("a writeFile request")["edits"]
    }
}

fn sample_disk() -> Vec<u8> {
    (0..4096).map(|i| (i * 7 + 3) as u8).collect()
}

fn appearance() -> Value {
    json!({
        "dark": false,
        "font": {"family": null, "weight": 400, "size": 13, "lineHeight": 22},
        "colors": {
            "background": "#ffffffff", "text": "#000000ff",
            "textDim": "#888888ff", "textMuted": "#aaaaaaff",
            "selection": "#b3d7ffff", "caret": "#ff00ffff"
        }
    })
}

fn press(x: f64, y: f64) -> Vec<Value> {
    vec![
        json!({"type": "down", "button": "left", "clicks": 1, "x": x, "y": y,
            "buttons": ["left"], "modifiers": []}),
        json!({"type": "up", "button": "left", "x": x, "y": y,
            "buttons": [], "modifiers": []}),
    ]
}

fn key(name: &str) -> Value {
    json!({"type": "key", "key": name, "modifiers": []})
}

fn shift_key(name: &str) -> Value {
    json!({"type": "key", "key": name, "modifiers": ["shift"]})
}

fn command_key(name: &str) -> Value {
    json!({"type": "key", "key": name, "modifiers": ["meta"]})
}

fn edit(command: &str) -> Value {
    json!({"type": "edit", "command": command})
}

fn paste(text: &str) -> Value {
    json!({"type": "edit", "command": "paste", "text": text})
}

fn has_colour(rgba: &[u8], colour: [u8; 3]) -> bool {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[..3] == colour)
}

#[test]
fn a_session_edits_undoes_copies_pastes_and_saves_a_patch() {
    let mut winc = Winc::open("session", sample_disk());
    let reply = winc.frame(vec![]);
    let result = &reply["result"];
    let data = wire::decode(result["data"].as_str().unwrap()).unwrap();
    let size = result["width"].as_u64().unwrap() * result["height"].as_u64().unwrap() * 4;
    assert_eq!(data.len(), size as usize);
    assert!(has_colour(&data, [255, 255, 255]));

    assert!(winc.frame(vec![key("3")]).get("result").is_some());
    assert!(winc.dirty);

    assert!(winc.frame(vec![edit("undo")]).get("result").is_some());
    assert!(!winc.dirty);

    let reply = winc.frame(vec![edit("selectAll"), edit("copy")]);
    let clipboard = reply["result"]["clipboard"].as_str().unwrap();
    assert!(clipboard.starts_with("03 0A 11"), "{clipboard}");

    assert!(winc.frame(vec![paste("AB CD")]).get("result").is_some());
    assert!(winc.dirty);
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 0, "length": 2, "base64": "q80="}])
    );
    assert_eq!(winc.writes.last().unwrap()["saveToken"], "1:7");
}

#[test]
fn a_press_and_keys_edit_the_hex_and_ascii_columns() {
    for scale in [1.0, 2.0] {
        let mut winc = Winc::open(&format!("columns-{scale}"), sample_disk());
        let (width, height) = ((1200.0 * scale) as u32, (800.0 * scale) as u32);

        winc.picture(press(9.0, 11.0), width, height, scale);
        winc.picture(vec![key("4"), key("5")], width, height, scale);
        assert_eq!(winc.save(), true);
        assert_eq!(
            winc.last_edits(),
            &json!([{"offset": 0, "length": 1, "base64": "RQ=="}])
        );

        winc.picture(press(1196.0, 11.0), width, height, scale);
        winc.picture(
            vec![
                key("Home"),
                key("ArrowRight"),
                key("ArrowRight"),
                key("Space"),
            ],
            width,
            height,
            scale,
        );
        assert_eq!(winc.save(), true);
        assert_eq!(
            winc.last_edits(),
            &json!([{"offset": 2, "length": 1, "base64": "IA=="}])
        );
    }
}

#[test]
fn the_caret_and_cursor_highlight_follow_focus() {
    let mut winc = Winc::open("focus", sample_disk());
    let first = winc.picture(vec![], 1200, 800, 1.0);
    assert!(!has_colour(&first, CARET));
    assert!(!has_colour(&first, SELECTION));

    winc.focus(json!(NODE));
    let focused = winc.picture(vec![], 1200, 800, 1.0);
    assert!(has_colour(&focused, CARET));
    assert!(has_colour(&focused, SELECTION));

    winc.focus(Value::Null);
    let blurred = winc.picture(vec![], 1200, 800, 1.0);
    assert!(!has_colour(&blurred, CARET));
    assert!(!has_colour(&blurred, SELECTION));

    let pressed = winc.picture(press(20.0, 10.0), 1200, 800, 1.0);
    assert!(has_colour(&pressed, CARET));
}

#[test]
fn dirty_reports_carry_increasing_versions() {
    let mut winc = Winc::open("versions", sample_disk());
    winc.picture(vec![], 1200, 800, 1.0);
    let before = winc.versions.last().unwrap().0.unwrap();
    assert!(!winc.versions.last().unwrap().1);

    winc.picture(vec![key("4")], 1200, 800, 1.0);
    let (version, dirty) = *winc.versions.last().unwrap();
    assert!(dirty);
    assert!(version.unwrap() > before);

    assert_eq!(winc.save(), true);
    winc.picture(vec![], 1200, 800, 1.0);
    assert!(!winc.versions.last().unwrap().1);
    assert_eq!(winc.versions.last().unwrap().0, Some(version.unwrap() + 1));
}

#[test]
fn external_changes_reload_clean_files_and_drop_dirty_edits() {
    let mut winc = Winc::open("clean-change", sample_disk());
    winc.picture(vec![], 1200, 800, 1.0);
    winc.replace_disk(vec![0xAB; 2048]);
    std::thread::sleep(Duration::from_millis(250));
    winc.picture(vec![], 1200, 800, 1.0);
    assert!(winc.notices.is_empty(), "{:?}", winc.notices);
    assert!(
        winc.reads
            .iter()
            .any(|read| read["offset"] == 0 && read["length"] == 2048)
    );

    let mut winc = Winc::open("dirty-change", sample_disk());
    winc.picture(vec![], 1200, 800, 1.0);
    winc.picture(vec![key("4")], 1200, 800, 1.0);
    assert!(winc.dirty);
    winc.replace_disk(vec![0xCD; 2048]);
    std::thread::sleep(Duration::from_millis(250));
    winc.picture(vec![], 1200, 800, 1.0);
    assert!(winc.notices.iter().any(|notice| notice["level"] == "error"));
    assert!(!winc.dirty);
    assert!(winc.reads.iter().any(|read| read["length"] == 2048));
    assert_eq!(winc.save(), true);
    assert_eq!(winc.last_edits(), &json!([]));
}

#[test]
fn a_large_change_set_streams_whole_file_chunks() {
    let size = 1 << 20;
    let mut winc = Winc::open("chunks", vec![0; size]);
    winc.picture(vec![], 1200, 800, 1.0);
    let hex = "41".repeat(256 << 10);
    winc.picture(vec![paste(&hex); 4], 1200, 800, 1.0);
    assert_eq!(winc.save(), true);

    assert_eq!(winc.writes.len(), 2);
    for (index, write) in winc.writes.iter().enumerate() {
        assert!(write.get("edits").is_none());
        assert_eq!(write["saveToken"], "1:7");
        assert_eq!(write["length"], size);
        assert_eq!(write["offset"], (index * (512 << 10)) as u64);
        let data = wire::decode(write["base64"].as_str().unwrap()).unwrap();
        assert_eq!(data, vec![b'A'; 512 << 10]);
    }
}

#[test]
fn an_oversized_change_set_is_refused_without_writing() {
    let mut winc = Winc::open_with(
        "too-large",
        sample_disk(),
        appearance(),
        json!({"revision": 48, "limits": {"messageOther": 1024, "inlineFileBytes": 1024}}),
    );
    winc.picture(vec![key("4")], 1200, 800, 1.0);
    assert!(winc.dirty);
    let reply = winc.save_reply(json!({}));
    assert_eq!(reply["error"]["code"], -32001, "{reply}");
    assert_eq!(
        reply["error"]["message"], "Too many edits to save in one request.",
        "{reply}"
    );
    assert!(winc.writes.is_empty());
    assert!(winc.dirty);
}

#[test]
fn an_inline_frame_shrinks_proportionally_and_leaves_small_ones_alone() {
    let mut winc = Winc::open("shrink", sample_disk());
    let small = winc.inline(vec![], 700, 200);
    let result = &small["result"];
    assert_eq!(result["width"].as_u64(), Some(700));
    assert_eq!(result["height"].as_u64(), Some(200));
    let data = wire::decode(result["data"].as_str().unwrap()).unwrap();
    assert_eq!(data.len(), 700 * 200 * 4);

    let large = winc.inline(vec![], 2000, 1000);
    let result = &large["result"];
    let width = result["width"].as_u64().unwrap();
    let height = result["height"].as_u64().unwrap();
    assert!(width < 2000 && height < 1000, "{large}");
    assert!((width as f64 / height as f64 - 2.0).abs() < 0.05);
    let data = wire::decode(result["data"].as_str().unwrap()).unwrap();
    assert_eq!(data.len(), (width * height * 4) as usize);
    assert!(data.len() <= 780_288, "{}", data.len());
}

#[test]
fn copying_the_ascii_column_returns_text_or_hex() {
    let mut winc = Winc::open("copy", sample_disk());
    let (width, height) = (800, 200);
    let mut events = press(790.0, 11.0);
    events.extend((0..5).map(|_| shift_key("ArrowLeft")));
    events.push(edit("copy"));
    let reply = winc.inline(events, width, height);
    assert_eq!(reply["result"]["clipboard"], "IPW^el", "{reply}");

    let reply = winc.inline(vec![edit("selectAll"), edit("copy")], width, height);
    let clipboard = reply["result"]["clipboard"].as_str().unwrap();
    assert!(clipboard.starts_with("03 0A 11"), "{clipboard}");
}

#[test]
fn an_unusable_font_setting_falls_back_to_the_platform_font() {
    let mut look = appearance();
    look["font"]["family"] = json!("   ");
    look["font"]["lineHeight"] = json!(0.5);
    let mut winc = Winc::open_with(
        "font",
        sample_disk(),
        look,
        json!({"revision": 48, "limits": {"chunkBytes": 524288}}),
    );
    let rgba = winc.picture(vec![], 1200, 800, 1.0);
    assert!(has_colour(&rgba, [255, 255, 255]));
    assert!(has_colour(&rgba, [0, 0, 0]));
}

#[test]
fn the_save_request_drops_fields_outside_the_location() {
    let mut winc = Winc::open("location", sample_disk());
    winc.picture(vec![key("4")], 1200, 800, 1.0);
    let reply = winc.save_reply(json!({
        "edits": [{"offset": 0, "length": 1, "base64": "////"}],
        "extra": true
    }));
    assert_eq!(reply["result"], true, "{reply}");
    let write = winc.writes.last().unwrap();
    let keys: Vec<&str> = write
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["edits", "path", "remote", "saveToken"]);
    assert_eq!(
        write["edits"],
        json!([{"offset": 0, "length": 1, "base64": "Qw=="}])
    );
}

#[test]
fn insert_and_delete_bytes_change_the_file_size() {
    let mut winc = Winc::open("resize", vec![0x11, 0x22, 0x33, 0x44]);
    winc.picture(vec![], 1200, 800, 1.0);
    winc.picture(
        vec![key("ArrowRight"), key("ArrowRight"), key("Insert")],
        1200,
        800,
        1.0,
    );
    winc.picture(vec![key("A"), key("A")], 1200, 800, 1.0);
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 1, "length": 0, "base64": "qg=="}])
    );
    assert_eq!(winc.disk, [0x11, 0xAA, 0x22, 0x33, 0x44]);

    // The cursor is on byte 2 (0x22); Delete removes it.
    winc.picture(vec![key("Delete")], 1200, 800, 1.0);
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 2, "length": 1, "base64": ""}])
    );
    assert_eq!(winc.disk, [0x11, 0xAA, 0x33, 0x44]);

    // The cursor stays on byte 2 (0x33); Backspace removes byte 1 (0xAA).
    winc.picture(vec![key("Backspace")], 1200, 800, 1.0);
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 1, "length": 1, "base64": ""}])
    );
    assert_eq!(winc.disk, [0x11, 0x33, 0x44]);
}

#[test]
fn command_delete_and_backspace_clear_nibbles_and_bytes() {
    let mut winc = Winc::open("clear", vec![0xAB, 0xCD]);
    winc.picture(vec![], 1200, 800, 1.0);
    winc.picture(vec![command_key("Delete")], 1200, 800, 1.0);
    winc.picture(vec![command_key("Backspace")], 1200, 800, 1.0);
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 0, "length": 1, "base64": "AA=="}])
    );
    assert_eq!(winc.disk, [0x00, 0xCD]);

    // A plain Delete removes the whole byte instead of clearing it.
    winc.picture(vec![key("Delete")], 1200, 800, 1.0);
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 0, "length": 1, "base64": ""}])
    );
    assert_eq!(winc.disk, [0xCD]);
}

#[test]
fn deleting_a_selection_removes_all_selected_bytes() {
    let mut winc = Winc::open("selection-delete", vec![0x10, 0x11, 0x12, 0x13, 0x14]);
    let mut events = vec![];
    events.extend((0..4).map(|_| shift_key("ArrowRight")));
    events.push(key("Delete"));
    winc.picture(events, 1200, 800, 1.0);
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 0, "length": 3, "base64": ""}])
    );
    assert_eq!(winc.disk, [0x13, 0x14]);
}

#[test]
fn cut_removes_the_selected_bytes() {
    let mut winc = Winc::open("cut", vec![0x41, 0x42, 0x43, 0x44]);
    let reply = winc.inline(
        vec![
            shift_key("ArrowRight"),
            shift_key("ArrowRight"),
            edit("cut"),
        ],
        1200,
        800,
    );
    assert_eq!(reply["result"]["clipboard"], "41 42", "{reply}");
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 0, "length": 2, "base64": ""}])
    );
    assert_eq!(winc.disk, [0x43, 0x44]);
}

#[test]
fn inserting_into_an_empty_file_starts_the_document() {
    let mut winc = Winc::open("empty", vec![]);
    winc.picture(vec![key("Insert")], 1200, 800, 1.0);
    winc.picture(vec![key("4"), key("1")], 1200, 800, 1.0);
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 0, "length": 0, "base64": "QQ=="}])
    );
    assert_eq!(winc.disk, [0x41]);
}

#[test]
fn undo_and_redo_cover_inserts_and_deletes_across_saves() {
    let mut winc = Winc::open("undo-resize", vec![0x11, 0x22]);
    winc.picture(vec![], 1200, 800, 1.0);
    winc.picture(vec![key("Insert")], 1200, 800, 1.0);
    assert!(winc.dirty);
    winc.picture(vec![edit("undo")], 1200, 800, 1.0);
    assert!(!winc.dirty);
    assert_eq!(winc.save(), true);
    assert_eq!(winc.last_edits(), &json!([]));

    winc.picture(vec![edit("redo")], 1200, 800, 1.0);
    assert!(winc.dirty);
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 0, "length": 0, "base64": "AA=="}])
    );
    assert_eq!(winc.disk, [0x00, 0x11, 0x22]);

    winc.picture(vec![edit("undo")], 1200, 800, 1.0);
    assert!(winc.dirty);
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 0, "length": 1, "base64": ""}])
    );
    assert_eq!(winc.disk, [0x11, 0x22]);
}

#[test]
fn a_large_change_set_after_a_delete_streams_the_new_size() {
    let size = 1 << 20;
    let mut winc = Winc::open("chunks-resize", vec![0; size]);
    winc.picture(vec![], 1200, 800, 1.0);
    let hex = "41".repeat(256 << 10);
    winc.picture(vec![paste(&hex); 4], 1200, 800, 1.0);
    winc.picture(vec![key("Delete")], 1200, 800, 1.0);
    assert_eq!(winc.save(), true);

    assert_eq!(winc.disk.len(), size - 1);
    assert_eq!(winc.writes.len(), 2);
    for (index, write) in winc.writes.iter().enumerate() {
        assert!(write.get("edits").is_none());
        assert_eq!(write["saveToken"], "1:7");
        assert_eq!(write["length"], (size - 1) as u64);
        assert_eq!(write["offset"], (index * (512 << 10)) as u64);
        let data = wire::decode(write["base64"].as_str().unwrap()).unwrap();
        let expected = if index == 0 {
            512 << 10
        } else {
            (512 << 10) - 1
        };
        assert_eq!(data.len(), expected);
        assert!(data.iter().all(|&byte| byte == b'A'));
    }
}

#[test]
fn a_single_hex_digit_replaces_the_start_of_a_selection() {
    let mut winc = Winc::open("selection-digit", vec![0x00, 0x00]);
    let mut events = vec![];
    events.extend((0..2).map(|_| shift_key("ArrowRight")));
    events.push(key("A"));
    winc.picture(events, 1200, 800, 1.0);
    winc.picture(vec![key("B")], 1200, 800, 1.0);
    assert_eq!(winc.save(), true);
    assert_eq!(
        winc.last_edits(),
        &json!([{"offset": 0, "length": 1, "base64": "qw=="}])
    );
    assert_eq!(winc.disk, [0xAB, 0x00]);
}

#[test]
fn wheel_scrolling_stays_put_and_hides_the_offscreen_caret() {
    let mut winc = Winc::open("wheel", sample_disk());
    winc.picture(vec![], 1200, 300, 1.0);
    winc.focus(json!(NODE));
    let top = winc.picture(vec![], 1200, 300, 1.0);
    assert!(has_colour(&top, CARET));

    let scrolled = winc.picture(
        vec![json!({"type": "wheel", "dy": 400.0, "modifiers": []})],
        1200,
        300,
        1.0,
    );
    assert!(!has_colour(&scrolled, CARET));
    let held = winc.picture(vec![], 1200, 300, 1.0);
    assert_eq!(held, scrolled);
    assert_ne!(scrolled, top);
}

#[test]
fn deleting_a_selection_larger_than_the_block_cache_is_refused() {
    let size = (64 * (64 << 10) + 1) as usize;
    let mut winc = Winc::open("large-delete", vec![0u8; size]);
    let reply = winc.inline(vec![edit("selectAll"), key("Delete")], 1200, 800);
    assert!(reply.get("result").is_some(), "{reply}");
    assert!(
        winc.notices.iter().any(|notice| notice["level"] == "error"),
        "{:?}",
        winc.notices
    );
    assert!(!winc.dirty);
    assert!(
        winc.reads
            .iter()
            .all(|read| read["length"].as_u64().unwrap_or(0) <= 64 << 10),
        "{:?}",
        winc.reads
    );
}
