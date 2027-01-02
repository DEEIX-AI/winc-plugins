use super::export::Export;
use super::*;
use crate::parts;
use std::collections::VecDeque;
use std::io::{BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use winc_plugin::{Cancel, Id, Incoming, ReleaseView, TileRequest, Tiles, ViewKey};

type Key = (u64, u64);
pub enum Event {
    Host(Incoming),
    Engine(u64, Option<Value>, Vec<u8>),
    File(u64, Value),
}

pub struct Process {
    child: Child,
    serial: u64,
    /// The font folders it started with.
    fonts: String,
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
    pub fn spawn(serial: u64, tx: SyncSender<Event>, fonts: String) -> Result<Self, RpcError> {
        let mut child = Command::new(std::env::current_exe().map_err(|_| failed())?)
            .args(["--worker", &fonts])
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
            fonts,
            snapshots: VecDeque::new(),
            cost: Duration::ZERO,
        })
    }
    /// Whether the ended process reached its memory limit. A panic exits with a code of its own.
    pub fn exhausted(&mut self) -> bool {
        self.child.wait().is_ok_and(|s| s.code() != Some(101))
    }
    pub fn write(&mut self, v: &Value) -> Result<(), RpcError> {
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

/// The pause between the last change in an included file and the new layout. Winc reads changed
/// files again in that time, and reports a save as a change on disk too.
const SETTLE: Duration = Duration::from_millis(200);
/// The longest wait for that pause while a file keeps changing.
const LONGEST: Duration = Duration::from_secs(1);

/// The preview width before Winc reports one.
const WIDTH: f64 = 600.0;

struct Tab {
    document: u64,
    /// Goes up with every layout the page asks for.
    layout: u64,
    /// The width of the preview that Winc reports.
    width: f64,
    /// When the page asks for the next one, and the latest time for that.
    refresh: Option<(Instant, Instant)>,
}

impl Tab {
    /// Asks for a layout after a pause.
    fn plan(&mut self) {
        let now = Instant::now();
        let end = self.refresh.map_or(now + LONGEST, |(_, end)| end);
        self.refresh = Some(((now + SETTLE).min(end), end));
    }
}

/// The path of a file for comparisons. Upper and lower case count as equal, some disks do not
/// tell them apart.
fn folded(file: &Value) -> Option<PathBuf> {
    let path = file["remote"]["path"].as_str().or(file["path"].as_str())?;
    Some(path.to_lowercase().into())
}

/// Whether a change of `changed` affects the file `included`: the same path or a folder above it.
fn affects(changed: &Value, included: &Value) -> bool {
    changed["remote"]["host"] == included["remote"]["host"]
        && folded(changed).is_some_and(|p| folded(included).is_some_and(|i| i.starts_with(p)))
}

/// The innermost open folder with the file.
pub fn root(folders: &[Value], file: &Value) -> Option<String> {
    let place = |v: &Value| {
        let remote = &v["remote"];
        let path = if remote.is_null() { v } else { remote };
        path["path"].as_str().map(str::to_owned)
    };
    let path = place(file)?;
    folders
        .iter()
        .filter(|folder| folder["remote"]["host"] == file["remote"]["host"])
        .filter_map(place)
        .filter(|folder| Path::new(&path).starts_with(folder))
        .max_by_key(String::len)
}

/// The containment root for reads requested while compiling the file.
pub fn allowed_root(folders: &[Value], file: &Value) -> Option<PathBuf> {
    if let Some(root) = root(folders, file) {
        return Some(PathBuf::from(root));
    }
    let path = file["path"].as_str().or(file["remote"]["path"].as_str())?;
    Path::new(path).parent().map(Path::to_path_buf)
}

/// The path with the home folder in place of a leading `~`.
pub fn expanded(path: &str) -> String {
    match (path.strip_prefix('~'), std::env::home_dir()) {
        (Some(rest), Some(home))
            if rest.is_empty() || rest.starts_with(std::path::is_separator) =>
        {
            format!("{}{rest}", home.display())
        }
        _ => path.to_owned(),
    }
}

/// The font folders of the settings for the file, one on each line. Relative ones start at the
/// open folder with the file and are left out for a file on a host.
fn font_folders(settings: &Value, folders: &[Value], file: &Value) -> String {
    let root = allowed_root(folders, file).filter(|_| file["remote"].is_null());
    let lines = settings["fontFolders"].as_str().unwrap_or_default().lines();
    let paths = lines.map(str::trim).filter(|line| !line.is_empty());
    let paths = paths.filter_map(|line| {
        let path = PathBuf::from(expanded(line));
        let path = if path.is_absolute() {
            path
        } else {
            root.as_ref()?.join(path)
        };
        path.to_str().map(str::to_owned)
    });
    paths.collect::<Vec<_>>().join("\n")
}

/// The width in points of a page without breaks, shown with 96 pixels per inch. The reported
/// width leaves out a margin of 12 pixels at each side of a narrow preview and of 32 pixels
/// otherwise. A document view always has 32, and pages up to 860 pixels wide.
fn flow_width(width: f64) -> f64 {
    let page = if width < 560.0 { width - 40.0 } else { width };
    (page.clamp(200.0, 860.0) * 0.75).round()
}

struct Server {
    host: Host,
    config: Config,
    tabs: HashMap<u64, Tab>,
    docs: Documents,
    mounts: HashMap<u64, u64>,
    /// Included files of every view.
    files: HashMap<u64, Vec<Value>>,
    /// Whether Winc reports changed files.
    watching: bool,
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
    /// Whether the previews show one page without breaks.
    continuous: bool,
    settings: Value,
    /// The theme of Winc.
    appearance: Value,
    /// The background and the text color of dark pages.
    night: Option<[Value; 2]>,
    exporting: Arc<AtomicBool>,
}

impl Server {
    fn new(host: Host) -> Self {
        Self {
            host,
            config: Config::default(),
            tabs: HashMap::new(),
            docs: Documents::default(),
            mounts: HashMap::new(),
            files: HashMap::new(),
            watching: false,
            workers: HashMap::new(),
            idle: None,
            queue: VecDeque::new(),
            active: None,
            serial: 0,
            tiles: Tiles::default(),
            warned_fonts: false,
            folders: vec![Value::Null],
            warned: HashMap::new(),
            continuous: false,
            settings: Value::Null,
            appearance: Value::Null,
            night: None,
            exporting: Arc::default(),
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
            self.files.remove(&view);
            self.report(view, None, vec![]);
        }
    }

    /// Asks for changes of files only while there is a preview.
    fn watch(&mut self) {
        let wanted = self.config.refresh && !self.files.is_empty();
        if self.watching != wanted {
            self.watching = wanted;
            let patterns = wanted.then_some(["*"]);
            self.host
                .request_then("winc/watchFiles", json!({"patterns":patterns}), |_, _| {});
        }
    }

    /// Whether the file on this machine is one of those searched for the main file of the view.
    fn searched(&self, view: u64, file: &Value) -> bool {
        let tab = self.mounts.get(&view).and_then(|tab| self.tabs.get(tab));
        let Some(buffer) = tab.and_then(|tab| self.docs.0.get(&tab.document)) else {
            return false;
        };
        let (Some(document), Some(file)) = (buffer.path.as_str(), folded(file)) else {
            return false;
        };
        let root = root(&self.folders, &buffer.file()).map(|root| root.to_lowercase());
        let document = document.to_lowercase();
        file != Path::new(&document)
            && file.extension().is_some_and(|e| e == "typ")
            && parts::folders(Path::new(&document), root.as_deref().map(Path::new))
                .any(|folder| file.parent() == Some(folder))
    }

    /// Plans a new layout of the pages the file on disk can change, or of all without a file.
    fn stored(&mut self, file: Option<&Value>) {
        self.plan(|server, view, files| {
            file.is_none_or(|p| {
                files.iter().any(|f| affects(p, f))
                    || p["remote"].is_null() && server.searched(view, p)
            })
        });
    }

    /// Plans a new layout of the pages for which `hit` is true.
    fn plan(&mut self, hit: impl Fn(&Self, u64, &[Value]) -> bool) {
        if !self.config.refresh {
            return;
        }
        let views = self
            .files
            .iter()
            .filter(|(view, files)| hit(self, **view, files));
        for view in views.map(|(view, _)| *view).collect::<Vec<_>>() {
            if let Some(tab) = self.mounts.get(&view).and_then(|t| self.tabs.get_mut(t)) {
                tab.plan();
            }
        }
    }

    /// Switches all previews between their pages and one page without breaks.
    fn flow(&mut self, continuous: bool) {
        if self.continuous != continuous {
            self.continuous = continuous;
            self.redraw();
        }
    }

    /// Chooses dark pages for the setting and the theme.
    fn shade(&mut self) {
        let dark = self.config.background
            && self.settings["dark"] == true
            && self.appearance["dark"] == true;
        let colors = &self.appearance["colors"];
        let night = dark.then(|| ["background", "text"].map(|name| colors[name].clone()));
        if self.night != night {
            self.night = night;
            self.redraw();
        }
    }

    /// Asks for a new layout of all previews at once.
    fn redraw(&mut self) {
        let now = Instant::now();
        for tab in self.tabs.values_mut() {
            tab.refresh = Some((now, now));
        }
    }

    /// Starts an export unless one is running.
    fn export(&self, context: &Value) {
        let file = json!({"path":context["path"],"remote":context["remote"]});
        let notify = |host: &Host, message: &Value| {
            host.notify("winc/notify", json!({"message":message,"level":"error"}));
        };
        if file["path"].is_null() && file["remote"].is_null() {
            return notify(&self.host, &json!(self.host.tr("export.unsaved")));
        }
        if self.exporting.swap(true, Relaxed) {
            return;
        }
        let exporting = self.exporting.clone();
        let export = Export {
            host: self.host.clone(),
            fonts: font_folders(&self.settings, &self.folders, &file),
            spec: self.config.spec.clone(),
            folders: self.folders.clone(),
            file,
            folder: self.settings["exportFolder"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned(),
        };
        thread::spawn(move || {
            let host = export.host.clone();
            if let Err(error) = export.run() {
                notify(&host, &error.to_value(host.messages())["message"]);
            }
            exporting.store(false, Relaxed);
        });
    }

    /// Asks for the layouts that are due. Returns the time until the next one.
    fn refresh(&mut self) -> Option<Duration> {
        let now = Instant::now();
        for (&id, tab) in &mut self.tabs {
            if tab.refresh.is_some_and(|(at, _)| at <= now) {
                tab.refresh = None;
                tab.layout += 1;
                self.config.render(&self.host, id, tab.layout);
            }
        }
        let next = self
            .tabs
            .values()
            .filter_map(|tab| Some(tab.refresh?.0))
            .min()?;
        Some(next.saturating_duration_since(now))
    }

    fn notify(&mut self, name: &str, p: Value) -> Result<(), RpcError> {
        match name {
            "winc/initialize" => {
                self.config = Config::init(&self.host.init());
                self.folders = vec![p["workspace"].clone()];
                self.add_folders(&p);
                self.settings = p["settings"].clone();
                self.appearance = p["appearance"].clone();
                self.continuous = self.settings["continuous"] == true;
                self.shade();
            }
            "winc/settingsChanged" => {
                let old = std::mem::replace(&mut self.settings, p["settings"].clone());
                if self.settings["continuous"] != old["continuous"] {
                    self.flow(self.settings["continuous"] == true);
                }
                if self.settings["fontFolders"] != old["fontFolders"] {
                    self.redraw();
                }
                self.shade();
            }
            "winc/appearanceChanged" => {
                self.appearance = p;
                self.shade();
            }
            "winc/action" if p["action"] == "continuous" => self.flow(!self.continuous),
            "winc/action" if p["action"] == "export" => self.export(&p["context"]),
            "winc/pageResized" if p["page"] == PAGE => {
                let tab = self.tabs.get_mut(&number(&p["tab"])?).ok_or_else(stale)?;
                let old = flow_width(tab.width);
                tab.width = p["width"].as_f64().unwrap_or(tab.width);
                if self.continuous && flow_width(tab.width) != old {
                    tab.plan();
                }
            }
            "winc/workspaceChanged" => self.folders[0] = p,
            "winc/foldersChanged" => {
                self.folders.truncate(1);
                self.add_folders(&p);
            }
            "winc/pageOpened" if p["page"] == PAGE => {
                let tab = number(&p["tab"])?;
                if !self.config.enabled {
                    self.config.render(&self.host, tab, 0);
                    return Ok(());
                }
                let id = number(&p["preview"]["document"])?;
                if self.tabs.len() >= 1024 || self.tabs.contains_key(&tab) {
                    return Err(busy());
                }
                self.tabs.insert(
                    tab,
                    Tab {
                        document: id,
                        layout: 0,
                        width: p["width"].as_f64().unwrap_or(WIDTH),
                        refresh: None,
                    },
                );
                self.config.render(&self.host, tab, 0);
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
                if name != "winc/documentOpened"
                    && let Some(b) = self.docs.0.get(&id)
                {
                    let file = b.file();
                    self.plan(|_, _, files| files.iter().any(|f| affects(&file, f)));
                }
                if name == "winc/documentClosed" {
                    self.docs.0.remove(&id);
                } else if name == "winc/documentOpened" || self.docs.0.contains_key(&id) {
                    self.docs.update(p, name == "winc/documentOpened")?;
                }
            }
            "winc/documentSaved" => self.stored(Some(&p)),
            "winc/filesChanged" if p["rescan"] == true => self.stored(None),
            "winc/filesChanged" => {
                for file in p["files"].as_array().into_iter().flatten() {
                    self.stored(Some(file));
                }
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
            if self.tabs.get(&tab).is_none_or(|t| t.document != doc)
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
            let buffer = self.docs.0.get(&doc);
            let root = buffer.and_then(|b| root(&self.folders, &b.file()));
            let fonts = buffer.map_or(String::new(), |b| {
                font_folders(&self.settings, &self.folders, &b.file())
            });
            let width = self.mounts.get(&j.key.0).and_then(|t| self.tabs.get(t));
            let width = width.filter(|_| self.continuous);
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
            m["spec"]["width"] = json!(width.map(|tab| flow_width(tab.width)));
            m["spec"]["night"] = json!(self.night);
            if self.workers.get(&j.key.0).is_some_and(|w| w.fonts != fonts) {
                self.workers.remove(&j.key.0);
            }
            if let std::collections::hash_map::Entry::Vacant(entry) = self.workers.entry(j.key.0) {
                self.serial += 1;
                let worker = match self.idle.take().filter(|w| w.fonts == fonts) {
                    Some(mut worker) => {
                        worker.cost = Duration::ZERO;
                        worker
                    }
                    None => Process::spawn(self.serial, tx.clone(), fonts)?,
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
        let (key, layout, cancelled, doc) = {
            let Some(a) = self.active.as_ref() else {
                return;
            };
            (
                a.job.key,
                a.job.name == LAYOUT,
                a.cancelled,
                a.job.params["input"]["document"].as_u64(),
            )
        };
        if self.workers.get(&key.0).is_none_or(|w| w.serial != serial) {
            return;
        }
        if let Some(path) = msg.as_ref().and_then(|m| m["read"].as_str())
            && layout
        {
            let doc = doc.unwrap();
            let Some(source) = self.docs.0.get(&doc).filter(|_| !cancelled) else {
                self.answer_worker(Value::Null);
                return;
            };
            let root = allowed_root(&self.folders, &source.file());
            let allowed = root.is_some_and(|root| {
                parts::within_root(&root, Path::new(path), source.remote.is_null())
            });
            if !allowed {
                self.answer_worker(json!({"error":"access denied"}));
                return;
            }
            let mut target = location(&source.remote["host"], Some(Path::new(path)));
            // A layout that ends without a result leaves only these.
            let files = self.files.entry(key.0).or_default();
            if !files.contains(&target) {
                files.push(target.clone());
            }
            if let Some(text) = self.docs.included(&target) {
                let reply = json!({"text":text});
                self.answer_worker(reply);
            } else {
                target["unsaved"] = json!(true);
                let tx = tx.clone();
                let read = self
                    .host
                    .request_then("winc/readFile", target, move |id, reply| {
                        let answer = reply.unwrap_or_else(
                            |error| json!({"error":error.to_value(&MESSAGES)["message"]}),
                        );
                        let _ = tx.send(Event::File(id, answer));
                    });
                if let Some(a) = self.active.as_mut() {
                    a.read = Some(read);
                }
            }
            return;
        }
        let mut a = self.active.take().unwrap();
        let layout = a.job.name == LAYOUT;
        let doc = a.job.params["input"]["document"].as_u64();
        let cost = a.started.elapsed();
        if layout && let Some(buffer) = doc.and_then(|id| self.docs.0.get_mut(&id)) {
            buffer.cost = cost;
        }
        if layout
            && !a.cancelled
            && let Some(list) = msg.as_ref().and_then(|m| m["files"].as_array())
            && let Some(source) = doc.and_then(|id| self.docs.0.get(&id))
        {
            let host = &source.remote["host"];
            let paths = list.iter().filter_map(Value::as_str).map(Path::new);
            let files = paths.map(|path| location(host, Some(path))).collect();
            self.files.insert(key.0, files);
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
        server.watch();
        let refresh = server.refresh();
        let event = match server.schedule(&tx).into_iter().chain(refresh).min() {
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
