//! Drives the plugin over its protocol the way Winc does.

use serde_json::{Value, json};
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use winc_plugin::wire;

const SHORT: &str = "#set page(width: 200pt, height: 100pt)\n";

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let name = format!("winc-typst-{name}-{}", std::process::id());
        let folder = Self(std::env::temp_dir().join(name));
        for (path, text) in files {
            folder.write(path, text);
        }
        folder
    }
    fn path(&self, path: &str) -> PathBuf {
        path.split('/').fold(self.0.clone(), |a, b| a.join(b))
    }
    fn write(&self, path: &str, text: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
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
    next: u64,
    snapshot: u64,
    renders: usize,
}
impl Drop for Winc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Winc {
    /// Opens the preview of a file in `folder`.
    fn open(folder: &Folder, file: &str) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_winc-typst"))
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
            next: 0,
            snapshot: 0,
            renders: 0,
        };
        let path = folder.path(file);
        let text = fs::read_to_string(&path).unwrap();
        winc.notify(
            "winc/initialize",
            json!({"protocol":1,"locale":"en-US","workspace":{"path":folder.0,"remote":null},
                "capabilities":{"documentView":{"version":1,"formats":["rgbaBase64"],
                "features":["text","links","sourceMap"],"placements":["preview"]}}}),
        );
        winc.notify(
            "winc/pageOpened",
            json!({"page":"typeset","tab":43,"path":path,"remote":null,
                "preview":{"document":17,"revision":1,"language":"typst"}}),
        );
        winc.notify(
            "winc/documentOpened",
            json!({"document":17,"revision":1,"path":path,"remote":null,"language":"typst",
                "text":text,"readOnly":false,"modified":false}),
        );
        winc
    }

    fn notify(&mut self, method: &str, params: Value) {
        let message = json!({"jsonrpc":"2.0","method":method,"params":params});
        wire::write(&mut self.input, &message).unwrap();
    }

    /// The next message that is not a file request.
    fn receive(&mut self, wait: Duration) -> Option<Value> {
        loop {
            let message = self.messages.recv_timeout(wait).ok()?;
            match message["method"].as_str() {
                Some("winc/readFile") => {
                    let path = Path::new(message["params"]["path"].as_str().unwrap());
                    let reply = match fs::read(path).map(String::from_utf8) {
                        Ok(Ok(text)) => json!({"result":{"text":text}}),
                        Ok(Err(data)) => {
                            json!({"result":{"base64":wire::encode(data.as_bytes())}})
                        }
                        Err(e) => json!({"error":{"code":-32001,"message":e.to_string()}}),
                    };
                    let mut answer = json!({"jsonrpc":"2.0","id":message["id"]});
                    for (key, value) in reply.as_object().unwrap() {
                        answer[key] = value.clone();
                    }
                    wire::write(&mut self.input, &answer).unwrap();
                }
                Some("winc/render") => {
                    if message["params"]["nodes"][0]["type"] == "documentView" {
                        self.renders += 1;
                    }
                    return Some(message);
                }
                _ => return Some(message),
            }
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let message = json!({"jsonrpc":"2.0","id":self.next,"method":method,"params":params});
        wire::write(&mut self.input, &message).unwrap();
        loop {
            let reply = self.receive(Duration::from_secs(60)).expect("a reply");
            if reply["id"] == json!(self.next) && reply.get("method").is_none() {
                return reply;
            }
        }
    }

    /// Typesets the document in a new view, as Winc does for a new node.
    fn layout(&mut self) -> Value {
        self.snapshot += 1;
        let key = 100 + self.snapshot;
        self.request(
            "winc/viewLayout",
            json!({"page":"typeset","tab":43,"id":"output","view":key,"snapshot":key,
                "input":{"kind":"document","document":17,"revision":1}}),
        )
    }

    fn pages(&mut self) -> usize {
        let reply = self.layout();
        let pages = reply["result"]["pages"].as_array();
        pages.unwrap_or_else(|| panic!("{reply}")).len()
    }

    fn text(&mut self, page: usize) -> String {
        let key = 100 + self.snapshot;
        let reply = self.request(
            "winc/viewLayer",
            json!({"view":key,"snapshot":key,"index":page,"kind":"text","start":0,
                "geometry":false}),
        );
        reply["result"]["text"].as_str().unwrap().trim().to_owned()
    }

    fn map(&mut self, purpose: &str, from: Value) -> Value {
        let key = 100 + self.snapshot;
        let mut params = json!({"view":key,"snapshot":key,"purpose":purpose});
        for (name, value) in from.as_object().unwrap() {
            params[name] = value.clone();
        }
        self.request("winc/viewMap", params)["result"].take()
    }

    /// Whether the plugin replaces its page, which makes Winc ask for a new layout.
    fn refreshes(&mut self, wait: Duration) -> bool {
        let before = self.renders;
        while self.renders == before {
            if self.receive(wait).is_none() {
                return false;
            }
        }
        true
    }
}

fn source(line: usize) -> Value {
    json!({"source":{"document":17,"revision":1,"line":line,"column":1}})
}

#[test]
fn a_part_is_shown_in_the_document_that_includes_it() {
    let main =
        format!("{SHORT}First\n#pagebreak()\n#include \"parts/two.typ\"\n#pagebreak()\nLast");
    let folder = Folder::new(
        "part",
        &[
            ("main.typ", &main),
            ("parts/two.typ", "\n\nSecond\n\nAnd more"),
        ],
    );
    let mut winc = Winc::open(&folder, "parts/two.typ");
    assert_eq!(winc.pages(), 3);
    assert_eq!(winc.text(0), "First");

    // Winc learns where the part starts and ends, and nothing for a whole document.
    let range = winc.layout()["result"]["sourceRange"].take();
    assert_eq!(range["start"]["index"], 1, "{range}");
    assert_eq!(range["end"]["index"], 1, "{range}");
    let y = |end: &str| range[end]["y"].as_f64().unwrap();
    assert!(y("end") - y("start") > 20.0, "{range}");
    let whole = Winc::open(&folder, "main.typ").layout();
    assert_eq!(whole["result"]["sourceRange"], Value::Null, "{whole}");

    // The source scrolls with its own page, also from its first and its last line.
    for line in [1, 3, 5] {
        let reply = winc.map("scroll", source(line));
        assert_eq!(reply["position"]["index"], 1, "line {line}: {reply}");
    }
    let reply = winc.map("jump", source(5));
    assert_eq!(reply["position"]["index"], 1, "{reply}");

    // A click goes to the file the text comes from.
    let click = |page| json!({"position":{"index":page,"x":20,"y":16}});
    let reply = winc.map("jump", click(1));
    assert_eq!(reply["source"]["document"], 17, "{reply}");
    assert_eq!(reply["source"]["line"], 3, "{reply}");
    let reply = winc.map("jump", click(0));
    assert_eq!(reply["source"]["document"], Value::Null, "{reply}");
    assert_eq!(reply["source"]["path"], json!(folder.path("main.typ")));
    assert_eq!(reply["source"]["line"], 2, "{reply}");
}

#[test]
fn the_first_lines_of_a_file_can_name_the_main_file() {
    let main = format!("{SHORT}#include \"part.typ\"\n#pagebreak()\nLast");
    let folder = Folder::new(
        "named",
        &[
            ("main.typ", &main),
            ("part.typ", "// !TYPST main = part.typ\nAlone"),
            ("other.typ", "// !TYPST main = missing.typ\nText"),
        ],
    );
    assert_eq!(Winc::open(&folder, "part.typ").pages(), 1);
    let reply = Winc::open(&folder, "other.typ").layout();
    let message = reply["error"]["data"]["diagnostics"][0]["message"].as_str();
    assert!(
        message.is_some_and(|m| m.contains("missing.typ")),
        "{reply}"
    );
}

#[test]
fn a_changed_file_updates_the_preview_without_an_edit() {
    let main = format!("{SHORT}#include \"part.typ\"");
    let folder = Folder::new("change", &[("main.typ", &main), ("part.typ", "Old")]);
    let mut winc = Winc::open(&folder, "main.typ");
    assert!(winc.refreshes(Duration::from_secs(60)), "the first render");
    assert_eq!(winc.pages(), 1);
    assert_eq!(winc.text(0), "Old");
    assert!(!winc.refreshes(Duration::from_secs(3)), "nothing changed");

    folder.write("part.typ", "New text");
    assert!(winc.refreshes(Duration::from_secs(10)), "a changed file");
    assert_eq!(winc.pages(), 1);
    assert_eq!(winc.text(0), "New text");

    // An error in the file goes away once the file is fixed.
    folder.write("part.typ", "#broken");
    assert!(winc.refreshes(Duration::from_secs(10)), "a broken file");
    assert!(winc.layout().get("error").is_some());
    folder.write("part.typ", "Fixed");
    assert!(winc.refreshes(Duration::from_secs(10)), "a fixed file");
    assert_eq!(winc.pages(), 1);
    assert_eq!(winc.text(0), "Fixed");
}
