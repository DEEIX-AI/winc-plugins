//! The pages for database files and servers. Each tab has a thread that owns its connection,
//! handles its events in order and renders it.

use crate::form::Form;
use crate::link::{Link, Size, error, lock};
use crate::output::{self, RESULT};
use crate::session::{Session, Source};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use winc_plugin::{Call, Fault, Handler, Host, Reply, has, number};

/// The page of a database file.
const FILE: &str = "database";
/// The page of a database server.
const SERVER: &str = "server";
/// Node types the page uses.
const NODES: [&str; 11] = [
    "box",
    "heading",
    "select",
    "input",
    "button",
    "table",
    "code",
    "svg",
    "text",
    "separator",
    "progress",
];

pub fn fault_key(_: Fault) -> &'static str {
    "failed"
}

/// What a tab shows.
enum Screen {
    Connect(Form),
    Browse(Box<Session>),
}

/// An event with its number.
type Event = (u64, String, Value);

struct Tab {
    events: Sender<Event>,
    /// The number of the last event.
    last: u64,
    link: Arc<Link>,
}

#[derive(Default)]
struct State {
    supported: bool,
    /// The folder of the window when it is on this computer.
    folder: Option<PathBuf>,
    tabs: HashMap<u64, Tab>,
}

#[derive(Default)]
pub struct Plugin {
    state: Mutex<State>,
}

fn connect(link: &Link, folder: Option<&Path>, url: String) -> Screen {
    let form = Form::new(folder, url);
    form.render(link);
    Screen::Connect(form)
}

/// Whether an event runs the query.
fn runs(method: &str, p: &Value) -> bool {
    let id = p["id"].as_str().unwrap_or_default();
    match method {
        "winc/click" => id == "run",
        "winc/submit" => id.starts_with("sql-"),
        _ => false,
    }
}

/// Shows a tab and handles its events until it closes.
fn run(link: &Arc<Link>, folder: Option<&Path>, params: Value, events: &Receiver<Event>) {
    let mut screen = if link.page == SERVER {
        connect(link, folder, String::new())
    } else {
        let path = params["path"]
            .as_str()
            .or(params["remote"]["path"].as_str());
        let name = path.and_then(|p| p.rsplit(['/', '\\']).next());
        link.shown().title = name.unwrap_or_default().to_owned();
        link.busy(0, false);
        match Session::open(link, Source::File(params)) {
            Ok(mut session) => {
                session.render(link, 0);
                Screen::Browse(Box::new(session))
            }
            Err(text) => return link.render(true, |_| json!([error(&text)])),
        }
    };
    for (number, method, p) in events {
        if link.cancelled(u64::MAX - 1) {
            return;
        }
        if link.cancelled(number) && method != "winc/change" {
            continue;
        }
        if method != "winc/input" {
            link.busy(number, runs(&method, &p));
        }
        screen = match screen {
            Screen::Connect(mut form) => match form.event(link, &method, &p) {
                Some((server, typed)) => {
                    let title = server.title();
                    let typed = if typed {
                        form.url.clone()
                    } else {
                        String::new()
                    };
                    match Session::open(link, Source::Server { server, typed }) {
                        Ok(mut session) => {
                            link.send("winc/setTitle", json!({"title":title}));
                            link.shown().title = title;
                            session.render(link, number);
                            Screen::Browse(Box::new(session))
                        }
                        Err(text) => {
                            *lock(&link.stop) = None;
                            form.error = Some(text);
                            form.render(link);
                            Screen::Connect(form)
                        }
                    }
                }
                None => {
                    if method != "winc/input" {
                        form.render(link);
                    }
                    Screen::Connect(form)
                }
            },
            Screen::Browse(mut session) => {
                if method == "winc/click"
                    && p["id"] == "disconnect"
                    && let Source::Server { typed, .. } = &mut session.source
                {
                    let url = std::mem::take(typed);
                    // Closing a connection waits for the server, which may not answer any more.
                    thread::spawn(move || drop(session));
                    *lock(&link.stop) = None;
                    link.reset();
                    link.send("winc/setTitle", json!({"title":""}));
                    connect(link, folder, url)
                } else {
                    session.handle(link, number, &method, &p);
                    Screen::Browse(session)
                }
            }
        };
        link.idle();
    }
}

impl Plugin {
    fn opened(&self, host: &Host, page: &'static str, p: Value) {
        let Ok(tab) = number(&p["tab"]) else { return };
        let link = Arc::new(Link::new(host.clone(), page, tab));
        link.shown().size = Size::opened(&p);
        let mut state = lock(&self.state);
        if !state.supported {
            return link.render(true, |_| json!([error(host.tr("upgrade"))]));
        }
        let (events, received) = channel();
        let folder = state.folder.clone();
        let entry = Tab {
            events,
            last: 0,
            link: link.clone(),
        };
        state.tabs.insert(tab, entry);
        thread::spawn(move || run(&link, folder.as_deref(), p, &received));
    }
}

/// The folder of a `workspace` object when it is on this computer.
fn local_folder(workspace: &Value) -> Option<PathBuf> {
    if !workspace["remote"].is_null() {
        return None;
    }
    workspace["path"].as_str().map(PathBuf::from)
}

impl Handler for Plugin {
    fn notify(&self, host: &Host, method: &str, p: Value) {
        match method {
            "winc/initialize" => {
                let init = host.init();
                let nodes = &init.capabilities()["nodes"];
                let mut state = lock(&self.state);
                state.supported = NODES.iter().all(|n| has(nodes, n));
                state.folder = local_folder(&init.params()["workspace"]);
            }
            "winc/workspaceChanged" => lock(&self.state).folder = local_folder(&p),
            "winc/pageOpened" => match p["page"].as_str() {
                Some(FILE) => self.opened(host, FILE, p),
                Some(SERVER) => self.opened(host, SERVER, p),
                Some(RESULT) => {
                    let Ok(tab) = number(&p["tab"]) else { return };
                    let state = lock(&self.state);
                    match output::source(&p["path"]).and_then(|t| state.tabs.get(&t)) {
                        Some(source) => source.link.result_opened(tab, &p),
                        None => output::blank(host, tab),
                    }
                }
                _ => {}
            },
            "winc/pageResized" => {
                let Ok(resized) = number(&p["tab"]) else {
                    return;
                };
                let state = lock(&self.state);
                if let Some(tab) = state.tabs.get(&resized) {
                    tab.link.resized(&p);
                }
                for tab in state.tabs.values() {
                    if *lock(&tab.link.output) == Some(resized) {
                        tab.link.result_resized(&p);
                    }
                }
            }
            "winc/pageClosed" => {
                let Ok(closed) = number(&p["tab"]) else {
                    return;
                };
                let mut state = lock(&self.state);
                if let Some(tab) = state.tabs.remove(&closed) {
                    tab.link.cancel(u64::MAX);
                    tab.link.forget_result();
                }
                for tab in state.tabs.values() {
                    let mut output = lock(&tab.link.output);
                    *output = output.filter(|t| *t != closed);
                }
            }
            "winc/change" | "winc/input" | "winc/submit" | "winc/click" | "winc/activate" => {
                let Ok(tab) = number(&p["tab"]) else { return };
                let mut state = lock(&self.state);
                let Some(tab) = state.tabs.get_mut(&tab) else {
                    return;
                };
                let id = p["id"].as_str().unwrap_or_default();
                match (method, id) {
                    ("winc/click", "cancel") => return tab.link.cancel(tab.last),
                    ("winc/click", "disconnect") => tab.link.cancel(tab.last),
                    ("winc/click", "below") => return tab.link.focus(),
                    ("winc/change", "view") => tab.link.switch(&p["value"]),
                    ("winc/input", _) if tab.link.typed(id, &p["value"]) => return,
                    ("winc/submit", _) => {
                        tab.link.typed(id, &p["value"]);
                    }
                    _ => {}
                }
                if runs(method, &p) {
                    if tab.link.shown().sql.trim().is_empty() {
                        return;
                    }
                    tab.link.open_result(method == "winc/submit");
                }
                // Enter on a focused card opens it like a click.
                let method = match method {
                    "winc/activate" => "winc/click",
                    method => method,
                };
                tab.last += 1;
                let _ = tab.events.send((tab.last, method.to_owned(), p));
            }
            _ => {}
        }
    }

    fn request(&self, _: &Host, _: &mut Call) -> Reply {
        Err(Fault::Method.into())
    }
}
