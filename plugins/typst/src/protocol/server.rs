use super::*;
use crate::world::{Version, version};
use std::collections::VecDeque;
use std::io::{BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use winc_plugin::{Cancel, Id, Incoming, ReleaseView, TileRequest, Tiles, ViewKey};

type Key = (u64, u64);
enum Event {
    Host(Incoming),
    Engine(u64, Option<Value>, Vec<u8>),
    File(u64, Value),
}

struct Process {
    child: Child,
    serial: u64,
    snapshots: VecDeque<(u64, Value)>,
    /// Time the slowest good layout took.
    cost: Duration,
}
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Process {
    fn spawn(serial: u64, tx: SyncSender<Event>) -> Result<Self, RpcError> {
        let mut child = Command::new(std::env::current_exe().map_err(|_| failed())?)
            .arg("--worker")
            // The allocator of macOS then returns freed large blocks at once.
            .env("MallocLargeCache", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| failed())?;
        let mut output = BufReader::new(child.stdout.take().unwrap());
        thread::spawn(move || {
            loop {
                let mut frame = wire::read(&mut output);
                let mut bytes = Vec::new();
                if let Some(len) = frame.as_ref().and_then(|m| m["pixels"].as_u64()) {
                    if len > 1 << 20 {
                        frame = None;
                    } else {
                        bytes.resize(len as usize, 0);
                        if output.read_exact(&mut bytes).is_err() {
                            frame = None
                        }
                    }
                }
                let eof = frame.is_none();
                if tx.send(Event::Engine(serial, frame, bytes)).is_err() || eof {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            serial,
            snapshots: VecDeque::new(),
            cost: Duration::ZERO,
        })
    }
    /// Whether the ended process reached its memory limit. A panic exits with a code of its own.
    fn exhausted(&mut self) -> bool {
        self.child.wait().is_ok_and(|s| s.code() != Some(101))
    }
    fn write(&mut self, v: &Value) -> Result<(), RpcError> {
        wire::write(self.child.stdin.as_mut().unwrap(), v).map_err(|_| failed())
    }
}

struct Job {
    id: Id,
    name: String,
    params: Value,
    key: Key,
    due: Instant,
    /// A compile error that waits for a pause in typing.
    error: Option<RpcError>,
}
struct Active {
    job: Job,
    started: Instant,
    deadline: Instant,
    read: Option<u64>,
    cancelled: bool,
}

/// The time between two looks at the files of the previews.
const CHECK: Duration = Duration::from_millis(500);

/// A file other than the document that a preview shows.
struct Used {
    /// Its `path` and `remote`.
    file: Value,
    /// Its state on this machine when it was read, and at the last look.
    read: Option<Version>,
    seen: Option<Version>,
}

struct Server {
    host: Host,
    config: Config,
    tabs: HashMap<u64, u64>,
    docs: Documents,
    mounts: HashMap<u64, u64>,
    workers: HashMap<u64, Process>,
    idle: Option<Process>,
    queue: VecDeque<Job>,
    active: Option<Active>,
    serial: u64,
    tiles: Tiles,
    warned_fonts: bool,
    /// The open folder and the folders added to the window.
    folders: Vec<Value>,
    /// Files with warnings, for every view.
    warned: HashMap<u64, Vec<Value>>,
    /// Files the last layout of every view asked for.
    used: HashMap<u64, Vec<Used>>,
    checked: Instant,
}

impl Server {
    fn new(host: Host) -> Self {
        Self {
            host,
            config: Config::default(),
            tabs: HashMap::new(),
            docs: Documents::default(),
            mounts: HashMap::new(),
            workers: HashMap::new(),
            idle: None,
            queue: VecDeque::new(),
            active: None,
            serial: 0,
            tiles: Tiles::default(),
            warned_fonts: false,
            folders: vec![Value::Null],
            warned: HashMap::new(),
            used: HashMap::new(),
            checked: Instant::now(),
        }
    }

    fn published(&self, (view, snapshot): Key) -> bool {
        self.workers
            .get(&view)
            .is_some_and(|w| w.snapshots.iter().any(|(s, _)| *s == snapshot))
    }

    // While compiling, the worker reads only replies to its file requests.
    fn sync_snapshots(&mut self, view: u64) {
        if self
            .active
            .as_ref()
            .is_some_and(|a| a.job.key.0 == view && (a.job.name == LAYOUT || a.cancelled))
        {
            return;
        }
        let Some(worker) = self.workers.get_mut(&view) else {
            return;
        };
        let keep: Vec<_> = worker.snapshots.iter().map(|(id, _)| *id).collect();
        if worker.write(&json!({"retain":keep})).is_err() {
            self.workers.remove(&view);
        } else if keep.is_empty() {
            self.idle = self.workers.remove(&view);
        }
    }

    fn cancel(&mut self, matches: impl Fn(&Job) -> bool, release: bool) {
        self.queue.retain(|j| {
            if !matches(j) {
                return true;
            }
            self.host.respond(&j.id, Err(Fault::Cancelled.into()));
            false
        });
        if let Some(a) = self.active.as_mut()
            && matches(&a.job)
        {
            let view = a.job.key.0;
            if release {
                self.workers.remove(&view);
                self.host.respond(&a.job.id, Err(Fault::Cancelled.into()));
                self.active = None;
            } else {
                a.cancelled = true;
                // The next layout waits for this one to end, unless it takes unusually long.
                if a.job.name == LAYOUT {
                    let cost = self.workers.get(&view).map_or(Duration::ZERO, |w| w.cost);
                    let end = Instant::now() + Duration::from_secs(1);
                    a.deadline = a.deadline.min(end.max(a.started + cost * 2));
                }
                if let Some(id) = a.read {
                    self.file_reply(id, Value::Null);
                }
            }
        }
    }

    fn release(&mut self, view: u64, snapshot: Option<u64>) {
        self.cancel(
            |j| j.key.0 == view && snapshot.is_none_or(|s| j.key.1 == s),
            snapshot.is_none(),
        );
        if let Some(worker) = self.workers.get_mut(&view) {
            worker
                .snapshots
                .retain(|(id, _)| snapshot.is_some_and(|s| *id != s));
            self.sync_snapshots(view);
        }
        if snapshot.is_none() {
            self.mounts.remove(&view);
            self.used.remove(&view);
            self.report(view, None, vec![]);
        }
    }

    fn notify(&mut self, name: &str, p: Value) -> Result<(), RpcError> {
        match name {
            "winc/initialize" => {
                self.config = Config::init(&self.host.init());
                self.folders = vec![p["workspace"].clone()];
                self.add_folders(&p);
            }
            "winc/workspaceChanged" => self.folders[0] = p,
            "winc/foldersChanged" => {
                self.folders.truncate(1);
                self.add_folders(&p);
            }
            "winc/pageOpened" if p["page"] == PAGE => {
                let tab = number(&p["tab"])?;
                if !self.config.enabled {
                    self.config.render(&self.host, tab);
                    return Ok(());
                }
                let id = number(&p["preview"]["document"])?;
                if self.tabs.len() >= 1024 || self.tabs.contains_key(&tab) {
                    return Err(busy());
                }
                self.tabs.insert(tab, id);
                self.config.render(&self.host, tab);
            }
            "winc/pageClosed" if p["page"] == PAGE => {
                let tab = number(&p["tab"])?;
                self.tabs.remove(&tab);
                let views: Vec<_> = self
                    .mounts
                    .iter()
                    .filter_map(|(&v, &t)| (t == tab).then_some(v))
                    .collect();
                for v in views {
                    self.release(v, None)
                }
            }
            "winc/documentOpened" | "winc/documentChanged" | "winc/documentClosed" => {
                let id = number(&p["document"])?;
                self.cancel(
                    |j| j.name == LAYOUT && j.params["input"]["document"] == id,
                    false,
                );
                if name == "winc/documentClosed" {
                    self.docs.0.remove(&id);
                } else if name == "winc/documentOpened" || self.docs.0.contains_key(&id) {
                    self.docs.update(p, name == "winc/documentOpened")?;
                }
            }
            // Files on other hosts are not looked at, so only a save in Winc tells.
            "winc/documentSaved" if !p["remote"].is_null() => {
                self.refresh(|files| files.iter().any(|f| f.file["remote"] == p["remote"]));
            }
            "winc/releaseView" => {
                let release = ReleaseView::parse(&p)?;
                self.release(release.view, release.snapshot);
            }
            _ => {}
        }
        Ok(())
    }

    fn enqueue(&mut self, id: &Id, name: &str, p: Value) -> Result<(), RpcError> {
        match name {
            "winc/save" | "winc/viewEdit" | "winc/revert" => return Err(Fault::Readonly.into()),
            LAYOUT | TILE | LAYER | MAP if self.config.enabled => {}
            _ => return Err(Fault::Method.into()),
        }
        if self.active.as_ref().is_some_and(|a| a.job.id == *id)
            || self.queue.iter().any(|j| j.id == *id)
        {
            return Err(invalid());
        }
        if self.queue.len() >= 32 || serde_json::to_vec(&p).unwrap().len() > 65536 {
            return Err(busy());
        }
        let ViewKey { view, snapshot } = ViewKey::parse(&p)?;
        let key = (view, snapshot);
        let mut due = Instant::now();
        if name == LAYOUT {
            let tab = number(&p["tab"])?;
            let input = &p["input"];
            let doc = number(&input["document"])?;
            if p["page"] != PAGE || p["id"] != NODE || input["kind"] != "document" {
                return Err(invalid());
            }
            if self.tabs.get(&tab) != Some(&doc)
                || self.mounts.get(&key.0).is_some_and(|t| *t != tab)
                || self.published(key)
                || self.active.as_ref().is_some_and(|a| a.job.key == key)
            {
                return Err(stale());
            }
            let buf = self.docs.0.get(&doc).ok_or_else(stale)?;
            if buf.revision != number(&input["revision"])? {
                return Err(stale());
            }
            due = buf.due();
            if !self.mounts.contains_key(&key.0) && self.mounts.len() >= 1024 {
                return Err(busy());
            }
            self.mounts.insert(key.0, tab);
            self.cancel(|j| j.name == LAYOUT && j.key.0 == key.0, false);
        } else {
            let count = self
                .queue
                .iter()
                .chain(self.active.iter().filter(|a| !a.cancelled).map(|a| &a.job))
                .filter(|j| j.name == name)
                .count();
            let max = match name {
                TILE => self.config.spec["limits"]["tileRequests"]
                    .as_u64()
                    .unwrap_or(4)
                    .min(4) as usize,
                _ => 2,
            };
            if count >= max {
                return Err(busy());
            }
            if !self.published(key) {
                return Err(stale());
            }
        }
        self.queue.push_back(Job {
            id: id.clone(),
            name: name.to_string(),
            params: p,
            key,
            due,
            error: None,
        });
        Ok(())
    }

    fn start(&mut self, j: &Job, tx: &SyncSender<Event>) -> Result<(), RpcError> {
        let mut m = json!({"method":j.name,"params":j.params});
        if j.name == LAYOUT {
            if self.workers.len() >= 4 && !self.workers.contains_key(&j.key.0) {
                return Err(busy());
            }
            let input = &j.params["input"];
            let doc = number(&input["document"])?;
            let root = self.docs.0.get(&doc).and_then(|b| self.root(b));
            let b = self.docs.0.get_mut(&doc).ok_or_else(stale)?;
            if b.revision != input["revision"] {
                return Err(stale());
            }
            b.last = None;
            b.first = None;
            m["spec"] = self.config.spec.clone();
            m["spec"]["text"] = json!(b.text);
            m["spec"]["root"] = json!(root);
            m["spec"]["path"] = b.path.clone();
            m["spec"]["remote"] = b.remote.clone();
            m["spec"]["document"] = json!(doc);
            m["spec"]["revision"] = json!(b.revision);
            if let std::collections::hash_map::Entry::Vacant(entry) = self.workers.entry(j.key.0) {
                self.serial += 1;
                let worker = match self.idle.take() {
                    Some(mut worker) => {
                        worker.cost = Duration::ZERO;
                        worker
                    }
                    None => Process::spawn(self.serial, tx.clone())?,
                };
                entry.insert(worker);
            }
        } else if !self.published(j.key) {
            return Err(stale());
        }
        let worker = self.workers.get_mut(&j.key.0).ok_or_else(stale)?;
        if worker.write(&m).is_err() {
            self.workers.remove(&j.key.0);
            return Err(failed());
        }
        Ok(())
    }

    /// Asks Winc for a new layout of the views whose files `changed`.
    fn refresh(&mut self, changed: impl Fn(&[Used]) -> bool) {
        let jobs = || self.queue.iter().chain(self.active.iter().map(|a| &a.job));
        let views: Vec<_> = self
            .used
            .iter()
            .filter(|(view, files)| {
                // A layout that has not ended yet reports the files again.
                changed(files) && !jobs().any(|j| j.name == LAYOUT && j.key.0 == **view)
            })
            .map(|(view, _)| *view)
            .collect();
        for view in views {
            if let Some(tab) = self.mounts.get(&view).copied() {
                self.release(view, None);
                // Winc keeps the layout of a node until the node is replaced.
                self.host
                    .notify("winc/render", json!({"page":PAGE,"tab":tab,"nodes":[]}));
                self.config.render(&self.host, tab);
            }
        }
    }

    /// Looks for changes to the files on this machine and returns when to look again.
    fn check(&mut self) -> Option<Duration> {
        let files = self.used.values_mut().flatten();
        let mut files = files.filter(|f| f.file["path"].is_string()).peekable();
        files.peek()?;
        if self.checked.elapsed() >= CHECK {
            let mut changed = false;
            for file in files {
                let now = file.file["path"].as_str().map(Path::new).and_then(version);
                // A file that is still being written differs at the next look.
                changed |= now != file.read && now == file.seen;
                file.seen = now;
            }
            if changed {
                self.refresh(|files| files.iter().any(|f| f.seen != f.read));
            }
            self.checked = Instant::now();
        }
        Some(CHECK.saturating_sub(self.checked.elapsed()))
    }

    fn schedule(&mut self, tx: &SyncSender<Event>) -> Option<Duration> {
        if let Some(a) = &self.active {
            if a.deadline > Instant::now() {
                return Some(a.deadline.saturating_duration_since(Instant::now()));
            }
            self.workers.remove(&a.job.key.0);
            self.host.respond(
                &a.job.id,
                Err(match a.job.name.as_str() {
                    _ if a.cancelled => Fault::Cancelled.into(),
                    LAYOUT => RpcError::new(Fault::Failed.code(), "slow"),
                    _ => failed(),
                }),
            );
            self.active = None;
        }
        while let Some(i) = self.queue.iter().position(|j| j.due <= Instant::now()) {
            let mut job = self.queue.remove(i).unwrap();
            if let Some(error) = job.error.take() {
                self.host.respond(&job.id, Err(error));
                continue;
            }
            match self.start(&job, tx) {
                Err(e) => self.host.respond(&job.id, Err(e)),
                Ok(()) => {
                    let timeout = Duration::from_secs(match job.name.as_str() {
                        LAYOUT => self.config.spec["limits"]["layoutSeconds"]
                            .as_u64()
                            .map_or(58, |s| s.saturating_sub(2).max(1)),
                        _ => 20,
                    });
                    let started = Instant::now();
                    self.active = Some(Active {
                        job,
                        started,
                        deadline: started + timeout,
                        read: None,
                        cancelled: false,
                    });
                    return Some(timeout);
                }
            }
        }
        self.queue
            .iter()
            .map(|j| j.due.saturating_duration_since(Instant::now()))
            .min()
    }

    fn engine(&mut self, serial: u64, msg: Option<Value>, bytes: Vec<u8>, tx: &SyncSender<Event>) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        let key = a.job.key;
        if self.workers.get(&key.0).is_none_or(|w| w.serial != serial) {
            return;
        }
        if let Some(path) = msg.as_ref().and_then(|m| m["read"].as_str())
            && a.job.name == LAYOUT
        {
            let doc = a.job.params["input"]["document"].as_u64().unwrap();
            let Some(source) = self.docs.0.get(&doc).filter(|_| !a.cancelled) else {
                self.answer_worker(Value::Null);
                return;
            };
            let mut target = location(&source.remote["host"], Some(Path::new(path)));
            if let Some(text) = self.docs.included(&target) {
                self.answer_worker(json!({"text":text}));
            } else {
                target["unsaved"] = json!(true);
                let tx = tx.clone();
                a.read = Some(
                    self.host
                        .request_then("winc/readFile", target, move |id, reply| {
                            let answer = reply.unwrap_or_else(
                                |error| json!({"error":error.to_value(&MESSAGES)["message"]}),
                            );
                            let _ = tx.send(Event::File(id, answer));
                        }),
                );
            }
            return;
        }
        let mut a = self.active.take().unwrap();
        let layout = a.job.name == LAYOUT;
        if let Some(files) = msg.as_ref().and_then(|m| m["files"].as_array()) {
            let files = files.iter().map(|file| {
                let read = serde_json::from_value(file["version"].clone()).unwrap_or_default();
                Used {
                    file: json!({"path":file["path"],"remote":file["remote"]}),
                    read,
                    seen: read,
                }
            });
            self.used.insert(key.0, files.collect());
        }
        let doc = a.job.params["input"]["document"].as_u64();
        let cost = a.started.elapsed();
        if layout && let Some(buffer) = doc.and_then(|id| self.docs.0.get_mut(&id)) {
            buffer.cost = cost;
        }
        let reply = match msg {
            None => {
                let exhausted = self
                    .workers
                    .remove(&key.0)
                    .is_some_and(|mut w| w.exhausted());
                Err(if exhausted { excessive() } else { failed() })
            }
            _ if a.cancelled => Err(Fault::Cancelled.into()),
            Some(mut m) if m.get("error").is_some() => {
                let compiled = !m["error"]["data"]["diagnostics"].is_null();
                let error = RpcError::from_value(m["error"].take());
                if layout && compiled && self.workers[&key.0].snapshots.front().is_some() {
                    a.job.error = Some(error);
                    a.job.due += Duration::from_millis(480);
                    self.queue.push_back(a.job);
                    return;
                }
                Err(error)
            }
            Some(_) if a.job.name == TILE && a.job.params["format"] == "rgbaFile" => {
                let sources: Vec<&Path> = self
                    .workers
                    .values()
                    .flat_map(|w| w.snapshots.iter().map(|(_, path)| path))
                    .chain(self.docs.0.values().map(|doc| &doc.path))
                    .filter_map(Value::as_str)
                    .map(Path::new)
                    .collect();
                let caps = ViewCaps::from_value(&self.config.spec);
                TileRequest::parse(&a.job.params, &caps)
                    .and_then(|r| self.tiles.deliver(&r, &bytes, &sources, &Cancel::default()))
            }
            Some(mut m) => {
                if let Some(message) = m["fontWarning"].as_str()
                    && !self.warned_fonts
                {
                    self.warned_fonts = true;
                    self.host
                        .notify("winc/notify", json!({"message":message,"level":"info"}));
                }
                if let Value::Array(warnings) = m["warnings"].take() {
                    self.report(key.0, doc, warnings);
                }
                Ok(m["result"].take())
            }
        };
        if layout
            && reply.is_ok()
            && let Some(worker) = self.workers.get_mut(&key.0)
        {
            let path = doc.and_then(|id| Some(self.docs.0.get(&id)?.path.clone()));
            worker.cost = worker.cost.max(cost);
            worker
                .snapshots
                .push_front((key.1, path.unwrap_or_default()));
            worker.snapshots.truncate(2);
        }
        if layout || a.cancelled {
            self.sync_snapshots(key.0);
        }
        self.host.respond(&a.job.id, reply);
    }

    fn add_folders(&mut self, p: &Value) {
        let folders = p["folders"].as_array().into_iter().flatten();
        self.folders.extend(folders.cloned());
    }

    /// The innermost open folder with the document.
    fn root(&self, buffer: &Buffer) -> Option<String> {
        let place = |v: &Value| {
            let remote = &v["remote"];
            let path = if remote.is_null() { v } else { remote };
            path["path"].as_str().map(str::to_owned)
        };
        let file = json!({"path":buffer.path,"remote":buffer.remote});
        let path = place(&file)?;
        self.folders
            .iter()
            .filter(|folder| folder["remote"]["host"] == file["remote"]["host"])
            .filter_map(place)
            .filter(|folder| Path::new(&path).starts_with(folder))
            .max_by_key(String::len)
    }

    /// Replaces the warnings of a view.
    fn report(&mut self, view: u64, doc: Option<u64>, warnings: Vec<Value>) {
        let mut files: Vec<Value> = vec![];
        let known = self.warned.remove(&view).unwrap_or_default();
        for w in warnings {
            let same = |f: &&mut Value| f["path"] == w["path"] && f["remote"] == w["remote"];
            let item = json!({"start":{"line":w["line"],"column":w["column"]},
                "end":{"line":w["endLine"],"column":w["endColumn"]},
                "severity":"warning","message":w["message"]});
            if let Some(file) = files.iter_mut().find(same) {
                file["items"].as_array_mut().unwrap().push(item);
            } else {
                files.push(json!({"path":w["path"],"remote":w["remote"],"items":[item]}));
            }
        }
        let others: Vec<_> = self.warned.values().flatten().collect();
        for file in &known {
            let same = |f: &Value| f["path"] == file["path"] && f["remote"] == file["remote"];
            // The warnings of another view stay when this view closes.
            let kept = doc.is_none() && others.iter().any(|f| same(f));
            if !kept && !files.iter().any(same) {
                files.push(json!({"path":file["path"],"remote":file["remote"],"items":[]}));
            }
        }
        files.retain(|f| !f["path"].is_null() || !f["remote"].is_null());
        if files.is_empty() {
            return;
        }
        let shown: Vec<_> = files
            .iter()
            .filter(|f| f["items"] != json!([]))
            .cloned()
            .collect();
        if !shown.is_empty() {
            self.warned.insert(view, shown);
        }
        let main = doc.and_then(|id| self.docs.0.get(&id));
        for file in &mut files {
            if let Some(main) = main
                && main.path == file["path"]
                && main.remote == file["remote"]
                && file["items"] != json!([])
            {
                file["revision"] = json!(main.revision);
            }
            // Only one of the two fields may be present.
            let unused = if file["path"].is_null() {
                "path"
            } else {
                "remote"
            };
            file.as_object_mut().unwrap().remove(unused);
        }
        self.host.notify(
            "winc/setDiagnostics",
            json!({"files":files,"replace":self.warned.is_empty()}),
        );
    }

    fn file_reply(&mut self, id: u64, result: Value) {
        if self.active.as_ref().is_some_and(|a| a.read == Some(id)) {
            self.answer_worker(result);
        }
    }

    fn answer_worker(&mut self, result: Value) {
        if let Some(a) = self.active.as_mut() {
            a.read = None;
            if let Some(w) = self.workers.get_mut(&a.job.key.0)
                && w.write(&result).is_err()
            {
                a.deadline = Instant::now();
            }
        }
    }

    fn incoming(&mut self, incoming: Incoming) -> bool {
        match incoming {
            Incoming::Request(r) => {
                if let Err(e) = self.enqueue(&r.id, &r.method, r.params) {
                    self.host.respond(&r.id, Err(e));
                }
            }
            Incoming::Notification { method, params } => {
                let _ = self.notify(&method, params);
            }
            Incoming::Cancel(id) => self.cancel(|j| j.id == id, false),
            Incoming::Exit => return false,
        }
        true
    }
}

pub fn serve() {
    let (tx, rx) = mpsc::sync_channel(2);
    let host = Host::stdio(messages());
    let input = tx.clone();
    host.spawn_stdin_reader(move |m| input.send(Event::Host(m)).is_ok());
    let mut server = Server::new(host);
    loop {
        let waits = [server.schedule(&tx), server.check()];
        let event = match waits.into_iter().flatten().min() {
            Some(wait) => match rx.recv_timeout(wait) {
                Ok(m) => m,
                Err(_) => continue,
            },
            None => match rx.recv() {
                Ok(m) => m,
                Err(_) => return,
            },
        };
        match event {
            Event::Host(m) => {
                if !server.incoming(m) {
                    return;
                }
            }
            Event::Engine(serial, msg, bytes) => server.engine(serial, msg, bytes, &tx),
            Event::File(id, result) => server.file_reply(id, result),
        }
    }
}
