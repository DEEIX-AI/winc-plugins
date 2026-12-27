//! The review page. Each tab has a thread that handles its events in order and talks to the
//! server in between.

use crate::forge::{
    Action, Check, Checks, Client, Comment, File, Filter, Issue, List, Method, Place, Pull, Repo,
    Spot, State, Summary, Thread, Verdict, clip, run,
};
use crate::links::{Goal, link};
use crate::patch::{self, Kind, Line};
use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Value, json};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use winc_plugin::{Call, Fault, Handler, Host, Reply};

const TAB: usize = 4;
/// Characters shown of a branch.
const MAX_BRANCH: usize = 40;
/// Lines of a diff in one text node, which allows 64 links.
const CHUNK: usize = 60;
/// Lines shown of a diff.
const MAX_LINES: usize = 2000;
/// Characters of all comments on the page, and of one of them.
const MAX_TEXT: usize = 500_000;
const MAX_COMMENT: usize = 65_536;
/// Bytes of both sides of a file in the diff editor, as the message to Winc has them.
const MAX_DIFF: usize = 1_000_000;
/// Characters kept of a title or a name.
const MAX_NAME: usize = 200;
/// Pages kept to go back to.
const MAX_TRAIL: usize = 20;
/// Cached list views and detail pages kept in memory for instant switching.
const MAX_LIST_CACHE: usize = 24;
const MAX_DETAIL_CACHE: usize = 16;
/// Labels shown of an entry in the list.
const MAX_LABELS: usize = 5;
/// The error code for a request that needs a recent action of the user.
const LATE: i32 = -32004;

#[derive(Default)]
pub struct Plugin {
    tabs: Mutex<HashMap<u64, Sender<(String, Value)>>>,
    /// Whether references open in a new tab.
    apart: Arc<AtomicBool>,
}

impl Plugin {
    /// Reads the settings in `values`.
    fn set(&self, values: &Value) {
        let apart = values["references"] == "tab";
        self.apart.store(apart, Ordering::Relaxed);
    }
}

/// Maximum size of a marker file, in bytes.
const MAX_MARKER: u64 = 4096;

/// Whether `segment` is a single normal path component.
fn normal_segment(segment: &str) -> bool {
    if segment.is_empty() || segment.contains(['/', '\\', '\0']) {
        return false;
    }
    let mut components = Path::new(segment).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

/// The file that stands for the page of `goal` in a tab of its own. Its extension names the
/// platform.
fn marker(repo: &Repo, platform: &str, goal: Goal) -> Option<PathBuf> {
    let folder = |key: &str| {
        let value = std::env::var_os(key).filter(|value| !value.is_empty());
        value.map(PathBuf::from)
    };
    let cache = if cfg!(windows) {
        folder("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        folder("HOME").map(|home| home.join("Library/Caches"))
    } else {
        folder("XDG_CACHE_HOME").or_else(|| folder("HOME").map(|home| home.join(".cache")))
    };
    let (kind, number) = match goal {
        Goal::Issue(number) => ("issue", number),
        Goal::Merge(number) => ("merge", number),
    };
    let base = cache
        .unwrap_or_else(std::env::temp_dir)
        .join("winc-pull-requests");
    let host = repo.host.replace(':', "_");
    if !normal_segment(&host) {
        return None;
    }
    let mut path = base.join(&host);
    let mut segments = 0usize;
    for segment in repo.path.split('/') {
        if !normal_segment(segment) {
            return None;
        }
        path.push(segment);
        segments += 1;
    }
    if segments < 2 {
        return None;
    }
    let file = format!("{kind}-{number}.winc-{platform}");
    if !normal_segment(&file) {
        return None;
    }
    path.push(file);
    path.starts_with(&base).then_some(path)
}

/// Reads the repository and the goal from the file at `path`.
fn read_marker(path: &str) -> Option<(Repo, Goal)> {
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_MARKER {
        return None;
    }
    let mut text = String::new();
    file.take(MAX_MARKER + 1).read_to_string(&mut text).ok()?;
    if text.len() as u64 > MAX_MARKER {
        return None;
    }
    let (address, goal) = text.trim().split_once(' ')?;
    Some((Repo::parse(address)?, Goal::read(goal)?))
}

/// The value of `mutex`, also after a panic while it was locked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Handler for Plugin {
    fn notify(&self, host: &Host, method: &str, p: Value) {
        if matches!(method, "winc/initialize" | "winc/settingsChanged") {
            return self.set(&p["settings"]);
        }
        let Some(tab) = p["tab"].as_u64() else { return };
        match method {
            "winc/pageOpened" => {
                let (events, received) = channel();
                lock(&self.tabs).insert(tab, events);
                let mut view = View::new(Link {
                    host: host.clone(),
                    page: p["page"].as_str().unwrap_or_default().to_owned(),
                    tab,
                    sent: None,
                });
                view.apart = self.apart.clone();
                let path = p["path"].as_str().map(str::to_owned);
                thread::spawn(move || view.run(path.as_deref(), received));
            }
            "winc/pageClosed" => drop(lock(&self.tabs).remove(&tab)),
            _ => {
                if let Some(events) = lock(&self.tabs).get(&tab) {
                    let _ = events.send((method.to_owned(), p));
                }
            }
        }
    }

    fn request(&self, _: &Host, _: &mut Call) -> Reply {
        Err(Fault::Method.into())
    }
}

/// Sends what a page shows.
struct Link {
    host: Host,
    page: String,
    tab: u64,
    /// The hash of the nodes that Winc has.
    sent: Option<u64>,
}

impl Link {
    fn send(&self, method: &str, mut params: Value) {
        params["page"] = self.page.as_str().into();
        params["tab"] = self.tab.into();
        self.host.notify(method, params);
    }

    /// Scrolls to the node `id`, or moves the keyboard focus there.
    fn go(&self, method: &str, id: &str) {
        let params = json!({"page":self.page,"tab":self.tab,"id":id});
        self.host.request_then(method, params, |_, _| ());
    }

    /// Shows `nodes` if they differ from what the page has.
    fn render(&mut self, nodes: Vec<Value>) {
        let nodes = Value::from(nodes);
        let mut hasher = DefaultHasher::new();
        nodes.to_string().hash(&mut hasher);
        let hash = hasher.finish();
        if self.sent.replace(hash) != Some(hash) {
            self.send("winc/render", json!({"width":"wide","nodes":nodes}));
        }
    }
}

/// Where the user writes about the code.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    /// The line with this index in the patch of the open file.
    Line(usize),
    /// The thread with this index.
    Thread(usize),
}

/// A change that needs a second click.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirm {
    Merge,
    Close,
}

/// A pull request on the page.
struct Open {
    pull: Pull,
    files: Vec<File>,
    /// Whether some files were left out.
    more: bool,
    /// The selected tab: 0 for the conversation, 1 for the files, 2 for the checks.
    tab: u64,
    /// The file whose diff is shown.
    file: Option<usize>,
    target: Option<Target>,
    confirm: Option<Confirm>,
    /// The index of the selected way to merge.
    method: usize,
    /// The text for `target`, and the text for the conversation.
    draft: String,
    comment: String,
    /// The commit that the diff starts from, and both sides of the files opened in an editor.
    base: Option<String>,
    texts: HashMap<usize, [String; 2]>,
}

/// An issue on the page.
struct Topic {
    issue: Issue,
    confirm: bool,
    /// The text of the comment field.
    comment: String,
}

/// What the page shows in place of the list.
enum Shown {
    Pull(Box<Open>),
    Issue(Box<Topic>),
}

impl Shown {
    fn summary(&self) -> &Summary {
        match self {
            Self::Pull(open) => &open.pull.summary,
            Self::Issue(topic) => &topic.issue.summary,
        }
    }
}

struct View {
    link: Link,
    /// Whether references open in a new tab.
    apart: Arc<AtomicBool>,
    repos: Vec<Repo>,
    repo: usize,
    client: Option<Client>,
    /// The file of the tab until its page was read.
    path: Option<String>,
    /// The text of the address field, shown without a repository.
    address: String,
    search: String,
    /// The search that found the entries of the list.
    query: String,
    /// Whether the list shows issues.
    issues: bool,
    /// The index of the shown filter.
    filter: usize,
    /// Last selected filter for pull requests (0) and issues (1).
    filters_by_kind: [usize; 2],
    list: List,
    /// Cached list results keyed by `(repo, issues, filter, query)` for 0ms tab/filter switching.
    list_cache: HashMap<(usize, bool, usize, String), List>,
    /// The pull request or the issue on the page. At most one of them is there.
    open: Option<Open>,
    topic: Option<Topic>,
    /// Cached detail pages keyed by `(repo, is_pull, number)` for instant re-entry.
    detail_cache: HashMap<(usize, bool, u64), Shown>,
    /// The pages that led to this one through references.
    trail: Vec<Shown>,
    /// The viewed marks of merge requests, which GitLab does not store.
    viewed: HashSet<(u64, String)>,
    /// Counts the texts that were sent from the comment field and from the field for a line or a
    /// reply. A field is empty under a new number.
    sent: [u64; 2],
    /// Whether the last event had to wait for the server.
    waited: bool,
    /// Whether the page waits for the server now.
    waits: bool,
    /// A message and whether it is an error.
    note: Option<(String, bool)>,
}

fn muted(text: impl Into<String>) -> Value {
    json!({"type":"text","muted":true,"text":text.into()})
}

/// The question `text` above the `buttons` that answer it.
fn ask(text: String, buttons: Vec<Value>) -> Value {
    json!({
        "type": "box",
        "style": "card",
        "gap": 8,
        "children": [
            {"type": "text", "spans": [{"text": text, "bold": true}]},
            row(buttons)
        ]
    })
}

fn row(children: Vec<Value>) -> Value {
    json!({"type":"box","direction":"row","gap":8,"children":children})
}

/// Vertically centers a single-line text node alongside `28px` toolbar buttons.
fn vcenter(node: Value) -> Value {
    json!({"type":"box","gap":4,"children":[{"type":"box"}, node]})
}

fn dim(text: impl Into<String>) -> Value {
    json!({"text":text.into(),"dim":true})
}

/// How long ago `at` was, or its date.
fn time(host: &Host, at: &str) -> String {
    let Ok(at) = at.parse::<Timestamp>() else {
        return at.to_owned();
    };
    let minutes = (Timestamp::now().as_second() - at.as_second()) / 60;
    let (key, n) = match minutes {
        ..1 => return host.tr("ago.now").to_owned(),
        1..60 => ("ago.minutes", minutes),
        60..1440 => ("ago.hours", minutes / 60),
        1440..43200 => ("ago.days", minutes / 1440),
        _ => {
            let at = at.to_zoned(TimeZone::system());
            return at.strftime("%Y-%m-%d").to_string();
        }
    };
    host.messages().format(key, &[("n", &n.to_string())])
}

/// The sign and the color of the state of a check.
fn sign(state: Checks) -> (&'static str, &'static str) {
    match state {
        Checks::Passed => ("✓", "ansi:green"),
        Checks::Failed => ("✗", "ansi:red"),
        Checks::Running => ("●", "ansi:yellow"),
        Checks::Skipped => ("–", "ansi:white"),
    }
}

/// `seconds` as minutes and seconds.
fn duration(seconds: i64) -> String {
    match seconds.max(0) {
        s @ 0..60 => format!("{s}s"),
        s => format!("{}m {}s", s / 60, s % 60),
    }
}

/// The index in an identifier such as `f12`.
fn index(id: &str, prefix: &str) -> Option<usize> {
    id.strip_prefix(prefix)?.parse().ok()
}

fn verdict(host: &Host, verdict: Verdict) -> Value {
    match verdict {
        Verdict::Approved => json!({"text":host.tr("approved"),"fg":"ansi:green"}),
        Verdict::Changes => json!({"text":host.tr("changed"),"fg":"ansi:red"}),
    }
}

/// The line below the title in the list.
fn facts(host: &Host, s: &Summary) -> Vec<Value> {
    let mut spans = vec![
        dim(s.name()),
        dim(" · "),
        json!(clip(&s.author, MAX_NAME)),
        dim(format!(" · {}", time(host, &s.updated))),
    ];
    if !s.usual {
        spans.push(dim(format!(" · → {}", clip(&s.to, MAX_BRANCH))));
    }
    if s.comments > 0 {
        let n = s.comments.to_string();
        let text = host.messages().format("comments", &[("n", &n)]);
        spans.push(dim(format!(" · {text}")));
    }
    if let Some(v) = s.verdict {
        spans.extend([dim(" · "), verdict(host, v)]);
    }
    if let Some(checks) = s.checks {
        let (sign, color) = sign(checks);
        spans.push(dim(" · "));
        spans.push(json!({"text":format!("{sign} CI"),"fg":color}));
    }
    for label in s.labels.iter().take(MAX_LABELS) {
        let label = clip(label, MAX_BRANCH);
        spans.push(dim(" · "));
        spans.push(json!({"text":label,"fg":"ansi:blue"}));
    }
    spans
}

/// The state of a pull request or issue in its semantic color.
fn state(host: &Host, state: State) -> Value {
    let (key, color, is_dim) = match state {
        State::Open => ("state.open", Some("ansi:green"), false),
        State::Draft => ("state.draft", Some("ansi:yellow"), false),
        State::Merged => ("state.merged", Some("ansi:magenta"), false),
        State::Closed => ("state.closed", Some("ansi:red"), false),
        State::Done => ("state.closed", Some("ansi:magenta"), false),
        State::Dropped => ("state.dropped", None, true),
    };
    let mut span = json!({"text": host.tr(key), "bold": true});
    if let Some(color) = color {
        span["fg"] = color.into();
    }
    if is_dim {
        span["dim"] = true.into();
    }
    span
}

/// The identifier and the locale key of the button of an action.
fn key(action: &Action) -> &'static str {
    match action {
        Action::Unschedule => "unschedule",
        Action::Close => "close",
        Action::Reopen => "reopen",
        Action::Draft => "todraft",
        Action::Ready => "ready",
        Action::Update => "update",
        Action::Rerun => "rerun",
        Action::Allow => "allow",
        Action::Start => "start",
        Action::Drop => "drop",
        Action::Merge { .. } | Action::Play(_) | Action::Resolve { .. } => "",
    }
}

/// `line` with spaces up to the next tab stop in place of tabs. Its first character is the mark of
/// the diff.
fn expand(line: &str) -> String {
    let mut out = String::new();
    let mut column = 0;
    for c in line.chars() {
        if c == '\t' {
            let spaces = TAB - (column + TAB - 1) % TAB;
            out.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
        } else {
            out.push(c);
            column += 1;
        }
    }
    out
}

/// Whether the line is at `spot`.
fn is_at(line: &Line, spot: Spot) -> bool {
    let number = if spot.old { line.old } else { line.new };
    number == Some(spot.line)
}

impl View {
    fn new(link: Link) -> Self {
        Self {
            link,
            apart: Arc::default(),
            repos: Vec::new(),
            repo: 0,
            client: None,
            path: None,
            address: String::new(),
            search: String::new(),
            query: String::new(),
            issues: false,
            filter: 0,
            filters_by_kind: [0; 2],
            list: List::default(),
            list_cache: HashMap::new(),
            open: None,
            topic: None,
            detail_cache: HashMap::new(),
            trail: Vec::new(),
            viewed: HashSet::new(),
            sent: [0; 2],
            waited: false,
            waits: false,
            note: None,
        }
    }

    /// Handles `events`. A tab for a reference has the `path` of its file.
    fn run(&mut self, path: Option<&str>, events: Receiver<(String, Value)>) {
        if let Some(path) = path {
            self.result(|view| view.start(path.to_owned()));
        } else {
            let remotes = run(&self.link.host, &["git", "remote", "-v"], "");
            if let Ok(output) = remotes {
                self.repos = Repo::remotes(&output.stdout);
            }
            self.result(|view| view.connect());
        }
        let mut queue = VecDeque::new();
        while let Some((method, p)) = queue.pop_front().or_else(|| events.recv().ok()) {
            let id = p["id"].as_str().unwrap_or_default();
            if method == "winc/input" {
                self.typed(id, p["value"].as_str().unwrap_or_default());
                continue;
            }
            // Winc scrolls only to the caret. The buttons below the field belong to it.
            if method == "winc/focused" && id.starts_with("draft") {
                self.link.go("winc/reveal", "field");
                continue;
            }
            if !matches!(&*method, "winc/click" | "winc/submit" | "winc/change") {
                continue;
            }
            if !matches!(id, "tabs" | "web" | "new") {
                self.note = None;
            }
            self.waited = false;
            self.result(|view| view.event(&method, id, &p));
            if self.waited {
                // The clicks in between were for what the page showed before.
                queue.extend(events.try_iter());
                queue.retain(|(method, _)| !matches!(&**method, "winc/click" | "winc/submit"));
            }
        }
    }

    /// Shows what the file at `path` stands for.
    fn start(&mut self, path: String) -> Result<(), String> {
        let host = &self.link.host;
        let found = read_marker(&path);
        self.path = Some(path);
        let (repo, goal) = found.ok_or_else(|| host.tr("failed").to_owned())?;
        self.repos = vec![repo.clone()];
        self.client = Some(Client::new(host, repo)?);
        let found = self.find(goal)?;
        self.enter(found);
        Ok(())
    }

    /// Runs `work`, shows its error and renders the page.
    fn result(&mut self, work: impl FnOnce(&mut Self) -> Result<(), String>) {
        // With a message there the action succeeded and only the reading after it failed.
        if let Err(reason) = work(self)
            && self.note.is_none()
        {
            self.note = Some((reason, true));
        }
        self.waits = false;
        self.show();
    }

    /// Says that the page waits for the server.
    fn busy(&mut self) {
        self.waited = true;
        self.waits = true;
        self.show();
    }

    /// Keeps what the user typed, except into a field whose text was sent since.
    fn typed(&mut self, id: &str, value: &str) {
        let comment = id == format!("comment{}", self.sent[0]);
        let draft = id == format!("draft{}", self.sent[1]);
        let field = match (&mut self.open, &mut self.topic) {
            _ if id == "address" => &mut self.address,
            _ if id == "search" => &mut self.search,
            (Some(open), _) if draft => &mut open.draft,
            (Some(open), _) if comment => &mut open.comment,
            (_, Some(topic)) if comment => &mut topic.comment,
            _ => return,
        };
        *field = value.to_owned();
    }

    /// Reads the list of the selected repository, using cache when available.
    fn connect(&mut self) -> Result<(), String> {
        self.client = None;
        let Some(repo) = self.repos.get(self.repo) else {
            self.list = List::default();
            return Ok(());
        };
        self.client = Some(Client::new(&self.link.host, repo.clone())?);
        self.show_list()
    }

    fn list_key(&self) -> (usize, bool, usize, String) {
        (
            self.repo,
            self.issues,
            self.filter,
            self.search.trim().to_owned(),
        )
    }

    /// Clears cached lists for the current repository after a mutation.
    fn invalidate_lists(&mut self) {
        let repo = self.repo;
        self.list_cache.retain(|(r, ..), _| *r != repo);
        self.list = List::default();
    }

    /// Displays the current list view from cache if present, otherwise fetches it.
    /// Keeps the previous list visible during fetch to avoid flicker, but clears it on error
    /// so entries from another filter are never shown under the newly selected filter.
    fn show_list(&mut self) -> Result<(), String> {
        let key = self.list_key();
        if let Some(cached) = self.list_cache.get(&key) {
            self.query = key.3;
            self.list = cached.clone();
            return Ok(());
        }
        self.busy();
        let result = self.load(None);
        if result.is_err() {
            self.list = List::default();
        }
        result
    }

    /// Reads the entries that the search finds, or those after `after`.
    fn load(&mut self, after: Option<&str>) -> Result<(), String> {
        let Some(client) = &self.client else {
            return self.connect();
        };
        if after.is_none() {
            self.query = self.search.trim().to_owned();
        }
        let (filter, search) = (self.filters()[self.filter], &*self.query);
        let mut found = match self.issues {
            true => client.issues(filter, search, after)?,
            false => client.list(filter, search, after)?,
        };
        if after.is_some() {
            let mut entries = std::mem::take(&mut self.list.entries);
            entries.append(&mut found.entries);
            found.entries = entries;
        }
        if self.list_cache.len() >= MAX_LIST_CACHE {
            self.list_cache.clear();
        }
        let key = (self.repo, self.issues, self.filter, self.query.clone());
        self.list_cache.insert(key, found.clone());
        self.list = found;
        Ok(())
    }

    /// The filters of the shown list.
    fn filters(&self) -> &'static [Filter] {
        match self.issues {
            true => &Filter::ISSUES,
            false => &Filter::PULLS,
        }
    }

    /// Reads what `goal` leads to.
    fn find(&self, goal: Goal) -> Result<Shown, String> {
        let failed = || self.link.host.tr("failed").to_owned();
        let client = self.client.as_ref().ok_or_else(failed)?;
        let number = match goal {
            Goal::Issue(number) => {
                if let Some(issue) = client.issue(number)? {
                    return Ok(Shown::Issue(Box::new(Topic {
                        issue,
                        confirm: false,
                        comment: String::new(),
                    })));
                }
                number
            }
            Goal::Merge(number) => number,
        };
        let (pull, files) = thread::scope(|scope| {
            let pull = scope.spawn(|| client.pull(number));
            let files = client.files(number);
            (pull.join(), files)
        });
        let pull = pull.map_err(|_| failed())??;
        let (mut files, more) = files?;
        // The files of a folder stand together, those of the root first.
        files.sort_by(|a, b| a.path.rsplit_once('/').cmp(&b.path.rsplit_once('/')));
        for file in &mut files {
            file.viewed |= self.viewed.contains(&(number, file.path.clone()));
        }
        Ok(Shown::Pull(Box::new(Open {
            pull,
            files,
            more,
            tab: 0,
            file: None,
            target: None,
            confirm: None,
            method: 0,
            draft: String::new(),
            comment: String::new(),
            base: None,
            texts: HashMap::new(),
        })))
    }

    /// Takes what the page shows in place of the list.
    fn leave(&mut self) -> Option<Shown> {
        let pull = self.open.take().map(|open| Shown::Pull(Box::new(open)));
        pull.or_else(|| Some(Shown::Issue(Box::new(self.topic.take()?))))
    }

    /// Stores `shown` in the detail cache for instant re-entry.
    fn cache_detail(&mut self, shown: Shown) {
        if self.detail_cache.len() >= MAX_DETAIL_CACHE {
            self.detail_cache.clear();
        }
        self.detail_cache.insert(self.place(&shown), shown);
    }

    /// Pops a cached detail matching `goal`, if any.
    fn take_cached_detail(&mut self, goal: Goal) -> Option<Shown> {
        match goal {
            Goal::Merge(number) => self.detail_cache.remove(&(self.repo, true, number)),
            Goal::Issue(number) => self
                .detail_cache
                .remove(&(self.repo, false, number))
                .or_else(|| {
                    matches!(self.client, Some(Client::GitHub(_)))
                        .then(|| self.detail_cache.remove(&(self.repo, true, number)))
                        .flatten()
                }),
        }
    }

    /// Cache key for `shown`: repository index, whether it is a pull request, and number.
    fn place(&self, shown: &Shown) -> (usize, bool, u64) {
        let pull = matches!(shown, Shown::Pull(_));
        (self.repo, pull, shown.summary().number)
    }

    /// Shows `shown` in place of what the page has.
    fn enter(&mut self, shown: Shown) {
        let s = shown.summary();
        let title = format!("{} {}", s.name(), clip(&s.title, MAX_NAME));
        self.link.send("winc/setTitle", json!({"title":title}));
        if let Some(prev) = self.leave() {
            self.cache_detail(prev);
        }
        self.path = None;
        match shown {
            Shown::Pull(open) => self.open = Some(*open),
            Shown::Issue(topic) => self.topic = Some(*topic),
        }
        self.sent = self.sent.map(|n| n + 1);
    }

    /// Reads what the page shows again.
    fn reread(&mut self) -> Result<(), String> {
        if let Some(path) = self.path.clone() {
            return self.start(path);
        }
        if self.topic.is_some() {
            return self.refresh();
        }
        let Some(open) = &self.open else {
            return self.load(None);
        };
        let found = self.find(Goal::Merge(open.pull.summary.number))?;
        if let (Shown::Pull(mut new), Some(last)) = (found, self.open.take()) {
            let shown = last.file.and_then(|i| last.files.get(i));
            new.file = shown.and_then(|f| new.files.iter().position(|n| n.path == f.path));
            new.tab = last.tab;
            new.comment = last.comment;
            new.draft = last.draft;
            self.open = Some(*new);
        }
        Ok(())
    }

    /// Shows the page of `goal` from cache when available, otherwise fetches it.
    fn follow(&mut self, goal: Goal) -> Result<(), String> {
        let found = match self.take_cached_detail(goal) {
            Some(cached) => cached,
            None => {
                self.busy();
                self.find(goal)?
            }
        };
        if let Some(last) = self.leave() {
            if self.trail.len() == MAX_TRAIL {
                let dropped = self.trail.remove(0);
                self.cache_detail(dropped);
            }
            self.trail.push(last);
        }
        self.enter(found);
        self.show();
        let place = self.main().0;
        self.link.go("winc/reveal", &place);
        Ok(())
    }

    /// Opens the page of `goal` in a new tab.
    fn open_apart(&self, goal: Goal) -> Result<(), String> {
        let Some(repo) = self.repos.get(self.repo) else {
            return Ok(());
        };
        let (platform, goal) = match (&self.client, goal) {
            (Some(Client::GitLab(_)), goal) => ("gitlab", goal),
            (_, Goal::Issue(number) | Goal::Merge(number)) => ("github", Goal::Issue(number)),
        };
        let (kind, number) = match goal {
            Goal::Issue(number) => ("issue", number),
            Goal::Merge(number) => ("merge", number),
        };
        let path = marker(repo, platform, goal)
            .ok_or_else(|| self.link.host.tr("badaddress").to_owned())?;
        let text = format!("https://{}/{} {kind}:{number}\n", repo.host, repo.path);
        path.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, text))
            .map_err(|e| e.to_string())?;
        let params = json!({"path":path.to_string_lossy()});
        self.link.host.notify("winc/openFile", params);
        Ok(())
    }

    /// Reads the comments again after one was sent, and the files if there are new commits.
    fn refresh(&mut self) -> Result<(), String> {
        if let (Some(client), Some(topic)) = (&self.client, &mut self.topic)
            && let Some(issue) = client.issue(topic.issue.summary.number)?
        {
            topic.issue = issue;
        }
        if let (Some(client), Some(open)) = (&self.client, &mut self.open) {
            let pull = client.pull(open.pull.summary.number)?;
            if pull.head != open.pull.head {
                return self.reread();
            }
            if let Some(Target::Thread(i)) = open.target {
                let same = |thread: &Thread| thread.node == open.pull.threads[i].node;
                open.target = pull.threads.iter().position(same).map(Target::Thread);
            }
            open.pull = pull;
        }
        Ok(())
    }

    fn event(&mut self, method: &str, id: &str, p: &Value) -> Result<(), String> {
        if let Some(goal) = p["url"].as_str().and_then(Goal::read) {
            return match self.apart.load(Ordering::Relaxed) {
                true => self.open_apart(goal),
                false => self.follow(goal),
            };
        }
        let listed = self.open.is_none() && self.topic.is_none();
        // Cmd+Enter or Ctrl+Enter in a field is a click on its button.
        let (method, id) = match (method, id) {
            ("winc/submit", id) if id.starts_with("comment") => ("winc/click", "comment"),
            ("winc/submit", id) if id.starts_with("draft") => ("winc/click", "post"),
            other => other,
        };
        match (method, id) {
            // The controls of the list are out of date once a page has opened.
            ("winc/change", "kind" | "filter" | "repo") if !listed => Ok(()),
            ("winc/submit", "address") | ("winc/click", "connect") => {
                let Some(repo) = Repo::parse(&self.address) else {
                    return Err(self.link.host.tr("badaddress").to_owned());
                };
                self.list_cache.clear();
                self.detail_cache.clear();
                self.busy();
                self.repos = vec![repo];
                let found = self.connect();
                if found.is_err() {
                    self.repos.clear();
                }
                found
            }
            ("winc/submit", "search") => {
                if let Some(goal) = Goal::parse(self.search.trim()) {
                    let gitlab = matches!(self.client, Some(Client::GitLab(_)));
                    self.follow(match goal {
                        Goal::Issue(number) if gitlab && !self.issues => Goal::Merge(number),
                        goal => goal,
                    })?;
                    self.search.clear();
                    return Ok(());
                }
                self.show_list()
            }
            ("winc/change", "kind") => {
                self.issues = p["value"] == 1;
                self.filter =
                    self.filters_by_kind[usize::from(self.issues)].min(self.filters().len() - 1);
                self.show_list()
            }
            ("winc/change", "filter") => {
                let filter = p["value"].as_u64().unwrap_or_default() as usize;
                self.filter = filter.min(self.filters().len() - 1);
                self.filters_by_kind[usize::from(self.issues)] = self.filter;
                self.show_list()
            }
            ("winc/change", "repo") => {
                self.repo = p["value"].as_u64().unwrap_or_default() as usize;
                self.connect()
            }
            ("winc/click", "refresh") => {
                self.busy();
                self.reread()
            }
            ("winc/click", "more") => {
                self.busy();
                let next = self.list.next.clone();
                self.load(next.as_deref())
            }
            ("winc/click", "back") => {
                let mut first_number = None;
                let drained = std::mem::take(&mut self.trail);
                for shown in drained {
                    first_number.get_or_insert(shown.summary().number);
                    self.cache_detail(shown);
                }
                if let Some(left) = self.leave() {
                    first_number.get_or_insert(left.summary().number);
                    self.cache_detail(left);
                }
                self.link.send(
                    "winc/setTitle",
                    json!({"title":self.link.host.tr("page.review")}),
                );
                if self.list.entries.is_empty() {
                    self.show_list()?;
                }
                if self
                    .list
                    .entries
                    .iter()
                    .any(|s| Some(s.number) == first_number)
                {
                    self.show();
                    let id = format!("n{}", first_number.unwrap_or_default());
                    self.link.go("winc/reveal", &id);
                }
                Ok(())
            }
            ("winc/click", "return") => {
                if let Some(last) = self.trail.pop() {
                    self.enter(last);
                }
                Ok(())
            }
            ("winc/click", "web") => {
                let url = match (&self.open, &self.topic) {
                    (Some(open), _) => Some(open.pull.url.clone()),
                    (_, Some(topic)) => Some(topic.issue.url.clone()),
                    _ => self.address(),
                };
                self.link.host.notify("winc/openUrl", json!({"url":url}));
                Ok(())
            }
            ("winc/click", "new") => {
                if let (Some(client), Some(url)) = (&self.client, self.address()) {
                    let url = format!("{url}/{}", client.new_issue());
                    self.link.host.notify("winc/openUrl", json!({"url":url}));
                }
                Ok(())
            }
            ("winc/click", "apart") => match (&self.open, &self.topic) {
                (Some(open), _) => self.open_apart(Goal::Merge(open.pull.summary.number)),
                (_, Some(topic)) => self.open_apart(Goal::Issue(topic.issue.summary.number)),
                _ => Ok(()),
            },
            ("winc/click", id) if listed => {
                let Some(number) = index(id, "n") else {
                    return Ok(());
                };
                self.follow(match self.issues {
                    true => Goal::Issue(number as u64),
                    false => Goal::Merge(number as u64),
                })
            }
            ("winc/click", id) if self.topic.is_some() => self.discuss(id),
            _ => self.review(method, id, p),
        }
    }

    /// Handles a click on the page of an issue.
    fn discuss(&mut self, id: &str) -> Result<(), String> {
        let Some(topic) = &mut self.topic else {
            return Ok(());
        };
        let number = topic.issue.summary.number;
        let action = match id {
            "comment" => None,
            "confirm" => Some(Action::Close),
            "drop" => Some(Action::Drop),
            "reopen" => Some(Action::Reopen),
            _ => {
                topic.confirm = id == "close";
                return Ok(());
            }
        };
        topic.confirm = false;
        self.busy();
        let (Some(client), Some(topic)) = (&self.client, &mut self.topic) else {
            return Ok(());
        };
        let done = match action {
            Some(action) => {
                client.act_on_issue(number, &action)?;
                self.invalidate_lists();
                match action {
                    Action::Reopen => "done.reopen",
                    _ => "done.issue",
                }
            }
            None => {
                let body = topic.comment.trim();
                if body.is_empty() {
                    return Err(self.link.host.tr("nocomment").to_owned());
                }
                client.comment_on_issue(number, body)?;
                topic.comment.clear();
                self.sent[0] += 1;
                "done.comment"
            }
        };
        self.note = Some((self.link.host.tr(done).to_owned(), false));
        self.refresh()
    }

    /// Handles an event of an open pull request.
    fn review(&mut self, method: &str, id: &str, p: &Value) -> Result<(), String> {
        let Some(open) = &mut self.open else {
            return Ok(());
        };
        if method == "winc/change" {
            if id == "tabs" {
                open.tab = p["value"].as_u64().unwrap_or_default();
            } else if id == "method" {
                open.method = p["value"].as_u64().unwrap_or_default() as usize;
            } else if let Some(i) = index(id, "v") {
                return self.mark(i, p["value"] == true);
            }
            return Ok(());
        }
        if method != "winc/click" {
            return Ok(());
        }
        match id {
            "comment" => return self.send(None),
            "approve" => return self.send(Some(Verdict::Approved)),
            "changes" => return self.send(Some(Verdict::Changes)),
            "post" => return self.post(),
            "diff" => return self.diff(),
            "next" => return self.next(),
            "cancel" => {
                open.target = None;
                open.draft.clear();
                self.sent[1] += 1;
            }
            "merge" => open.confirm = Some(Confirm::Merge),
            "close" => open.confirm = Some(Confirm::Close),
            "dismiss" => open.confirm = None,
            "confirm" | "later" => {
                let method = open.pull.merge.methods.get(open.method).copied();
                let action = match (open.confirm.take(), method) {
                    (Some(Confirm::Merge), Some(method)) => Action::Merge {
                        method,
                        later: id == "later",
                    },
                    (Some(Confirm::Close), _) => Action::Close,
                    _ => return Ok(()),
                };
                return self.act(action);
            }
            _ => {}
        }
        if let Some(action) = open.pull.actions.iter().find(|action| key(action) == id)
            && *action != Action::Close
        {
            let action = action.clone();
            return self.act(action);
        }
        if let Some(job) = index(id, "j")
            .and_then(|i| open.pull.checks.get(i))
            .and_then(|check| check.job.clone())
        {
            return self.act(Action::Play(job));
        }
        if let Some(thread) = index(id, "s").and_then(|i| open.pull.threads.get(i)) {
            let action = Action::Resolve {
                thread: thread.node.clone(),
                resolved: !thread.resolved,
            };
            return self.act(action);
        }
        if let Some(i) = index(id, "u") {
            let path = open.pull.threads.get(i).map(|thread| &thread.path);
            open.file = open.files.iter().position(|file| Some(&file.path) == path);
            open.tab = 1;
            open.target = None;
            self.show();
            self.link.go("winc/reveal", &format!("k{i}"));
            return Ok(());
        }
        if let Some(i) = index(id, "f") {
            open.file = (open.file != Some(i)).then_some(i);
            open.target = None;
            self.show();
            self.link.go("winc/reveal", id);
            return Ok(());
        }
        let target = index(id, "l")
            .map(Target::Line)
            .or_else(|| index(id, "t").map(Target::Thread));
        if target.is_some() && open.target != target {
            open.target = target;
            self.show();
            self.link
                .go("winc/focus", &format!("draft{}", self.sent[1]));
        }
        Ok(())
    }

    /// Changes the pull request and reads it again.
    fn act(&mut self, action: Action) -> Result<(), String> {
        self.busy();
        let (Some(client), Some(open)) = (&self.client, &self.open) else {
            return Ok(());
        };
        client.act(&open.pull, &action)?;
        if !matches!(action, Action::Resolve { .. }) {
            self.invalidate_lists();
        }
        let done = match action {
            Action::Merge { later: false, .. } => "done.merge",
            Action::Merge { .. } => "done.later",
            Action::Close => "done.close",
            Action::Reopen => "done.reopen",
            Action::Allow | Action::Rerun | Action::Start | Action::Play(_) => "done.run",
            Action::Update => "done.update",
            _ => "",
        };
        if !done.is_empty() {
            self.note = Some((self.link.host.tr(done).to_owned(), false));
        }
        self.refresh()
    }

    /// Sets the viewed mark of a file. The page shows it before the server has it.
    fn mark(&mut self, i: usize, viewed: bool) -> Result<(), String> {
        let (Some(client), Some(open)) = (&self.client, &mut self.open) else {
            return Ok(());
        };
        let Some(file) = open.files.get_mut(i) else {
            return Ok(());
        };
        file.viewed = viewed;
        if viewed && open.file == Some(i) {
            open.file = None;
            open.target = None;
        }
        let mark = (open.pull.summary.number, file.path.clone());
        if matches!(client, Client::GitLab(_)) {
            match viewed {
                true => self.viewed.insert(mark),
                false => self.viewed.remove(&mark),
            };
            return Ok(());
        }
        self.show();
        let (Some(client), Some(open)) = (&self.client, &mut self.open) else {
            return Ok(());
        };
        let result = client.view(&open.pull, &mark.1, viewed);
        if result.is_err() {
            open.files[i].viewed = !viewed;
        }
        result
    }

    /// Marks the open file as viewed and opens the following file that is not.
    fn next(&mut self) -> Result<(), String> {
        let Some(open) = &mut self.open else {
            return Ok(());
        };
        let Some(i) = open.file else { return Ok(()) };
        let count = open.files.len();
        let following = (i + 1..count).chain(0..i).find(|i| !open.files[*i].viewed);
        open.files[i].viewed = true;
        open.target = None;
        open.file = following;
        self.show();
        let shown = following.unwrap_or(i);
        self.link.go("winc/reveal", &format!("f{shown}"));
        self.mark(i, true)
    }

    /// Sends the text of the conversation field, as a review with `verdict`.
    fn send(&mut self, verdict: Option<Verdict>) -> Result<(), String> {
        self.busy();
        let (Some(client), Some(open)) = (&self.client, &mut self.open) else {
            return Ok(());
        };
        let body = open.comment.trim();
        if body.is_empty() && verdict != Some(Verdict::Approved) {
            return Err(self.link.host.tr("nocomment").to_owned());
        }
        match verdict {
            Some(verdict) => client.review(&open.pull, verdict, body)?,
            None => client.comment(&open.pull, body)?,
        }
        open.comment.clear();
        self.sent[0] += 1;
        if verdict.is_some() {
            self.invalidate_lists();
        }
        let key = match verdict {
            Some(Verdict::Approved) => "done.approved",
            Some(Verdict::Changes) => "done.changed",
            None => "done.comment",
        };
        self.note = Some((self.link.host.tr(key).to_owned(), false));
        self.refresh()
    }

    /// Sends the text about a line or for a thread.
    fn post(&mut self) -> Result<(), String> {
        self.busy();
        let (Some(client), Some(open)) = (&self.client, &mut self.open) else {
            return Ok(());
        };
        let body = open.draft.trim();
        if body.is_empty() {
            return Err(self.link.host.tr("nocomment").to_owned());
        }
        match open.target {
            Some(Target::Thread(i)) => {
                let Some(thread) = open.pull.threads.get(i) else {
                    return Ok(());
                };
                client.reply(&open.pull, &thread.id, body)?;
            }
            Some(Target::Line(i)) => {
                let Some(file) = open.file.and_then(|f| open.files.get(f)) else {
                    return Ok(());
                };
                let lines = patch::lines(file.patch.as_deref().unwrap_or_default());
                let Some(line) = lines.get(i) else {
                    return Ok(());
                };
                let place = Place {
                    file,
                    old: line.old,
                    new: line.new,
                };
                client.comment_on(&open.pull, &place, body)?;
            }
            None => return Ok(()),
        }
        open.target = None;
        open.draft.clear();
        self.sent[1] += 1;
        self.note = Some((self.link.host.tr("done.comment").to_owned(), false));
        self.refresh()
    }

    /// Opens both sides of the shown file in a diff editor.
    fn diff(&mut self) -> Result<(), String> {
        self.busy();
        let host = self.link.host.clone();
        let (Some(client), Some(open)) = (&self.client, &mut self.open) else {
            return Ok(());
        };
        let Some((i, file)) = open.file.and_then(|i| Some((i, open.files.get(i)?))) else {
            return Ok(());
        };
        let base = match &open.base {
            Some(base) => base.clone(),
            None => client.base(&open.pull)?,
        };
        open.base = Some(base.clone());
        if !open.texts.contains_key(&i) {
            let read = |skip: bool, path: &str, commit: &str| match skip {
                true => Ok(String::new()),
                false => client.content(path, commit),
            };
            let (old, new) = thread::scope(|scope| {
                let old = scope.spawn(|| read(file.status == 'A', &file.old_path, &base));
                let new = read(file.status == 'D', &file.path, &open.pull.head);
                (old.join(), new)
            });
            let old = old.map_err(|_| host.tr("failed").to_owned())??;
            let texts = [old, new?];
            let size = |text: &String| json!(text).to_string().len();
            if texts.iter().map(size).sum::<usize>() > MAX_DIFF {
                return Err(host.tr("toolarge").to_owned());
            }
            if texts.iter().any(|text| text.contains('\0')) {
                return Err(host.tr("nopatch").to_owned());
            }
            open.texts.insert(i, texts);
        }
        let number = open.pull.summary.number;
        let name = file.path.rsplit('/').next().unwrap_or_default();
        let side = |text: &str, path: &str, commit: &str| json!({"title":format!("{path} @ {}", clip(commit, 8)),"text":text});
        let [old, new] = &open.texts[&i];
        let params = json!({"id":format!("{number}:{}", clip(&file.path, MAX_NAME)),
            "title":clip(name, MAX_NAME),"left":side(old, &file.old_path, &base),
            "right":side(new, &file.path, &open.pull.head)});
        let wait = std::time::Duration::from_secs(30);
        host.request("winc/showDiff", params, wait, &Default::default())
            .map(drop)
            .map_err(|e| match e.code() {
                LATE => host.tr("again").to_owned(),
                _ => (e.to_value(host.messages())["message"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
            })
    }

    /// Shows the page: a single minimalist top bar above a full-height scrollable canvas.
    fn show(&mut self) {
        let divider = if self.waits {
            json!({"type":"progress","value":null})
        } else {
            json!({"type":"separator"})
        };
        let head = match (&self.open, &self.topic) {
            (Some(open), _) => vec![self.bar(&open.pull.url, &open.pull.summary.name()), divider],
            (_, Some(topic)) => vec![
                self.bar(&topic.issue.url, &topic.issue.summary.name()),
                divider,
            ],
            _ => self.head(divider),
        };
        let (id, gap, nodes) = self.main();
        self.link.render(vec![
            json!({"type":"box","gap":8,"children":head}),
            json!({"type":"box","id":id,"grow":true,"gap":gap,"children":nodes}),
        ]);
    }

    /// The identifier, the gap and the nodes of the part that scrolls.
    fn main(&self) -> (String, u64, Vec<Value>) {
        match (&self.open, &self.topic) {
            (Some(open), _) => {
                let mut nodes = self.top(open);
                nodes.push(self.pull(open));
                (format!("p{}", open.pull.summary.number), 14, nodes)
            }
            (_, Some(topic)) => {
                let mut nodes = self.top_of_issue(topic);
                nodes.extend(self.issue(topic));
                (format!("i{}", topic.issue.summary.number), 14, nodes)
            }
            _ => ("list".to_owned(), 4, self.entries()),
        }
    }

    /// Quiet inline result note (success or error only; loading uses the 2px top progress bar).
    fn status_note(&self) -> Option<Value> {
        let (text, error) = self.note.as_ref()?;
        let color = if *error { "ansi:red" } else { "ansi:green" };
        Some(json!({"type":"text","spans":[{"text":text,"fg":color}]}))
    }

    /// Comment composer placed naturally at the end of a discussion stream.
    fn composer(&self, comment: &str, mut buttons: Vec<Value>) -> Vec<Value> {
        let host = &self.link.host;
        let writes = self.open.as_ref().is_some_and(|open| open.target.is_some());
        buttons.insert(0, json!({"type":"box"}));
        buttons.push(json!({
            "type": "button",
            "id": "comment",
            "primary": !writes,
            "text": host.tr("comment")
        }));
        vec![
            json!({"type":"separator"}),
            json!({
                "type": "box",
                "style": "card",
                "gap": 8,
                "children": [
                    {
                        "type": "input",
                        "id": format!("comment{}", self.sent[0]),
                        "multiline": true,
                        "value": comment,
                        "placeholder": host.tr("write")
                    },
                    row(buttons),
                ]
            }),
        ]
    }

    /// The buttons that review a pull request.
    fn verdicts(&self, open: &Open) -> Vec<Value> {
        let mut buttons = Vec::new();
        if matches!(open.pull.summary.state, State::Open | State::Draft) {
            if open.pull.requests {
                let text = self.link.host.tr("changes");
                buttons.push(json!({"type":"button","id":"changes","text":text}));
            }
            if open.pull.approves {
                let text = self.link.host.tr("approve");
                buttons.push(json!({"type":"button","id":"approve","text":text}));
            }
        }
        buttons
    }

    /// The error that the empty list shows in place of entries.
    fn error(&self) -> Option<&str> {
        let (text, error) = self.note.as_ref()?;
        (*error && !self.waits && self.list.entries.is_empty()).then_some(text)
    }

    fn button(&self, id: &str, icon: &str) -> Value {
        json!({"type":"button","id":id,"icon":icon,"text":self.link.host.tr(id)})
    }

    /// A button that shows only its icon.
    fn small(&self, id: &str, icon: &str) -> Value {
        let mut button = self.button(id, icon);
        button["compact"] = true.into();
        button
    }

    fn refresh_button(&self) -> Value {
        let mut button = self.small("refresh", "winc:refresh");
        if self.waits {
            button["disabled"] = true.into();
        }
        button
    }

    fn head(&self, divider: Value) -> Vec<Value> {
        let host = &self.link.host;
        if self.repos.is_empty() {
            return vec![
                json!({"type": "heading", "text": host.tr("page.review")}),
                muted(host.tr("norepo")),
                row(vec![
                    json!({"type":"box","children":[{"type":"input","id":"address",
                        "value":self.address,"placeholder":"https://github.com/owner/name"}]}),
                    json!({"type":"button","id":"connect","primary":true,
                        "text":host.tr("connect")}),
                ]),
            ];
        }
        let kind = json!({
            "type": "select",
            "id": "kind",
            "kind": "buttons",
            "options": [host.tr("kind.pulls"), host.tr("kind.issues")],
            "value": usize::from(self.issues),
        });
        let filters: Vec<&str> = (self.filters().iter())
            .map(|filter| match filter {
                Filter::Open => host.tr("filter.open"),
                Filter::Review => host.tr("filter.review"),
                Filter::Assigned => host.tr("filter.assigned"),
                Filter::Mine => host.tr("filter.mine"),
                Filter::Merged => host.tr("filter.merged"),
                Filter::Closed => host.tr("filter.closed"),
            })
            .collect();
        let filter = json!({
            "type": "select",
            "id": "filter",
            "kind": "dropdown",
            "compact": true,
            "options": filters,
            "value": self.filter,
        });
        let search = json!({
            "type": "input",
            "id": "search",
            "value": self.search,
            "placeholder": host.tr("search"),
            "tooltip": host.tr("search.tip"),
        });
        let mut nav = vec![kind, filter, json!({"type":"box"}), search];
        if self.repos.len() > 1 {
            let names: Vec<&str> = self.repos.iter().map(|r| r.path.as_str()).collect();
            nav.push(json!({
                "type": "select",
                "id": "repo",
                "kind": "dropdown",
                "compact": true,
                "icon": "winc:git-branch",
                "options": names,
                "value": self.repo,
                "tooltip": host.tr("repo"),
            }));
        }
        if self.issues && self.client.is_some() {
            nav.push(self.small("new", "winc:add"));
        }
        nav.push(self.refresh_button());
        nav.extend(self.web());
        let mut nodes = vec![row(nav), divider];
        if let Some(note) = self.status_note().filter(|_| !self.list.entries.is_empty()) {
            nodes.push(note);
        }
        nodes
    }

    /// The button with the icon of the platform, which opens the web page.
    fn web(&self) -> Option<Value> {
        Some(match self.client.as_ref()? {
            Client::GitHub(_) => self.small("web", "icons/github.svg"),
            Client::GitLab(_) => self.small("web", "icons/gitlab.svg"),
        })
    }

    /// The address of the repository.
    fn address(&self) -> Option<String> {
        let repo = self.repos.get(self.repo)?;
        Some(format!("https://{}/{}", repo.host, repo.path))
    }

    /// The controls above a pull request or an issue whose web page is `url`.
    fn bar(&self, url: &str, number: &str) -> Value {
        let host = &self.link.host;
        let mut controls = vec![self.button("back", "icons/back.svg")];
        if let Some(last) = self.trail.last() {
            let prev = last.summary().name();
            let text = (host.messages()).format("return", &[("number", &prev)]);
            controls.push(json!({"type":"button","id":"return","text":text}));
        }
        let crumb = match self.repos.get(self.repo) {
            Some(repo) => format!("{}  ·  {number}", clip(&repo.path, MAX_BRANCH)),
            None => number.to_owned(),
        };
        controls.push(vcenter(muted(crumb)));
        if let Some(note) = self.status_note() {
            controls.push(vcenter(note));
        }
        controls.push(self.refresh_button());
        controls.push(self.small("apart", "winc:export"));
        if url.starts_with("https://") {
            controls.extend(self.web());
        }
        row(controls)
    }

    /// The nodes above the text of an issue.
    fn top_of_issue(&self, topic: &Topic) -> Vec<Value> {
        let host = &self.link.host;
        let issue = &topic.issue;
        let s = &issue.summary;
        let about = json!([
            state(host, s.state),
            dim(format!(" · {} · ", s.name())),
            json!({"text": clip(&s.author, MAX_NAME), "bold": true}),
            dim(format!(" · {}", time(host, &s.updated)))
        ]);
        let mut nodes = vec![
            json!({"type":"heading","text":clip(&s.title, MAX_NAME * 2)}),
            json!({"type":"text","spans":about}),
        ];
        let mut spans = Vec::new();
        let assignees = issue.assignees.join(", ");
        for (key, value, accent) in [
            ("labels", s.labels.join(", "), true),
            ("assignees", assignees, false),
            ("milestone", issue.milestone.clone(), false),
        ] {
            if !value.is_empty() {
                if !spans.is_empty() {
                    spans.push(dim("  ·  "));
                }
                spans.push(dim(format!("{} ", host.tr(key))));
                let value = clip(&value, MAX_NAME);
                spans.push(if accent {
                    json!({"text": value, "fg": "ansi:blue"})
                } else {
                    json!(value)
                });
            }
        }
        if !spans.is_empty() {
            nodes.push(json!({"type":"text","spans":spans}));
        }
        let button = |id: &str, name: &str| json!({"type":"button","id":id,"text":host.tr(name)});
        if topic.confirm {
            let drops = issue.actions.contains(&Action::Drop);
            let name = if drops { "complete" } else { "close" };
            let mut buttons = vec![button("confirm", name)];
            buttons[0]["primary"] = true.into();
            if drops {
                buttons.push(button("drop", "drop"));
            }
            buttons.push(button("dismiss", "cancel"));
            let number = s.name();
            let text = (host.messages()).format("issue.ask", &[("number", &number)]);
            nodes.push(ask(text, buttons));
        } else {
            let mut actions = Vec::new();
            for action in [Action::Close, Action::Reopen] {
                if issue.actions.contains(&action) {
                    actions.push(button(key(&action), key(&action)));
                }
            }
            if !actions.is_empty() {
                nodes.push(row(actions));
            }
        }
        nodes.push(json!({"type":"separator"}));
        nodes
    }

    fn issue(&self, topic: &Topic) -> Vec<Value> {
        let issue = &topic.issue;
        let mut left = MAX_TEXT;
        let mut nodes = self.talk(&issue.body, issue.partial, &issue.comments, &mut left);
        nodes.extend(self.composer(&topic.comment, Vec::new()));
        nodes
    }

    /// The nodes above the tabs of a pull request.
    fn top(&self, open: &Open) -> Vec<Value> {
        let host = &self.link.host;
        let pull = &open.pull;
        let s = &pull.summary;
        let about = json!([
            state(host, s.state),
            dim(format!(" · {} · ", s.name())),
            json!({"text": clip(&s.author, MAX_NAME), "bold": true}),
            dim(format!(
                " · {} → {}",
                clip(&s.from, MAX_BRANCH),
                clip(&s.to, MAX_BRANCH)
            )),
            dim(format!(" · {}", time(host, &s.updated)))
        ]);
        let mut nodes = vec![
            json!({"type":"heading","text":clip(&s.title, MAX_NAME * 2)}),
            json!({"type":"text","spans":about}),
        ];
        let mut facts = Vec::new();
        if let Some(v) = s.verdict {
            facts.push(verdict(host, v));
        }
        if !pull.waiting.is_empty() {
            let text = format!("○ CI {}", host.tr("waiting"));
            facts.push(json!({"text":text,"fg":"ansi:yellow"}));
        }
        if let Some((text, color)) = self.counts(&pull.checks) {
            facts.push(json!({"text":text,"fg":color}));
        }
        if matches!(s.state, State::Open | State::Draft) {
            let color = match pull.merge.status {
                "merge.ready" => "ansi:green",
                "merge.conflicts" => "ansi:red",
                _ => "ansi:yellow",
            };
            facts.push(json!({"text":host.tr(pull.merge.status),"fg":color}));
        }
        let mut spans = Vec::new();
        for fact in facts {
            if !spans.is_empty() {
                spans.push(dim("  ·  "));
            }
            spans.push(fact);
        }
        if !spans.is_empty() {
            nodes.push(json!({"type":"text","spans":spans}));
        }
        if let Some(confirm) = open.confirm {
            nodes.push(self.confirm(open, confirm));
        } else {
            let mut actions_row = Vec::new();
            if pull.actions.contains(&Action::Allow) {
                let mut allow = self.button("allow", "winc:run");
                allow["primary"] = true.into();
                actions_row.push(allow);
            }
            if pull.merge.now || pull.merge.later {
                actions_row.push(
                    json!({"type":"button","id":"merge","icon":"winc:git-branch",
                    "primary":pull.merge.ready,"text":host.tr("merge")}),
                );
            }
            for action in &pull.actions {
                if !matches!(action, Action::Allow | Action::Rerun | Action::Start) {
                    let id = key(action);
                    actions_row.push(json!({"type":"button","id":id,"text":host.tr(id)}));
                }
            }
            if !actions_row.is_empty() {
                nodes.push(row(actions_row));
            }
        }
        nodes
    }

    /// How many checks passed or failed, and the color for that.
    fn counts(&self, checks: &[Check]) -> Option<(String, &'static str)> {
        let count = |state: Checks| checks.iter().filter(|c| c.state == state).count();
        let state = [Checks::Failed, Checks::Running, Checks::Passed]
            .into_iter()
            .find(|state| count(*state) > 0)?;
        let name = match state {
            Checks::Failed => "checks.failed",
            Checks::Running => "checks.running",
            _ => "checks.passed",
        };
        let all = checks.len() - count(Checks::Skipped);
        let (n, all) = (count(state).to_string(), all.to_string());
        let text = (self.link.host.messages()).format(name, &[("n", &n), ("all", &all)]);
        let (sign, color) = sign(state);
        Some((format!("{sign} {text}"), color))
    }

    /// Asks before a merge or a close.
    fn confirm(&self, open: &Open, confirm: Confirm) -> Value {
        let host = &self.link.host;
        let merge = &open.pull.merge;
        let button = |id: &str, name: &str, primary: bool| json!({"type":"button","id":id,"primary":primary,"text":host.tr(name)});
        let number = open.pull.summary.name();
        let to = clip(&open.pull.summary.to, MAX_BRANCH);
        let values = [("number", number.as_str()), ("branch", to.as_str())];
        let mut buttons = Vec::new();
        let question = match confirm {
            Confirm::Close => {
                buttons.push(button("confirm", "close", true));
                "close.ask"
            }
            Confirm::Merge => {
                let methods: Vec<&str> = (merge.methods.iter())
                    .map(|method| match method {
                        Method::Merge => host.tr("method.merge"),
                        Method::Squash => host.tr("method.squash"),
                        Method::Rebase => host.tr("method.rebase"),
                    })
                    .collect();
                if methods.len() > 1 {
                    buttons.push(json!({"type":"select","kind":"dropdown","compact":true,
                        "id":"method","options":methods,"value":open.method}));
                }
                if merge.now {
                    buttons.push(button("confirm", "merge", true));
                }
                if merge.later {
                    buttons.push(button("later", "later", !merge.now));
                }
                "merge.ask"
            }
        };
        buttons.push(button("dismiss", "cancel", false));
        ask(host.messages().format(question, &values), buttons)
    }

    fn entries(&self) -> Vec<Value> {
        let host = &self.link.host;
        let mut nodes = Vec::new();
        for (idx, s) in self.list.entries.iter().enumerate() {
            if idx > 0 {
                nodes.push(json!({"type": "separator"}));
            }
            let mut title = vec![json!({"text":clip(&s.title, MAX_NAME * 2),"bold":true})];
            match s.state {
                State::Draft => title.push(json!({
                    "text": format!("  {}", host.tr("state.draft")),
                    "fg": "ansi:yellow",
                })),
                State::Merged => title.push(json!({
                    "text": format!("  {}", host.tr("state.merged")),
                    "fg": "ansi:magenta",
                })),
                State::Closed => title.push(json!({
                    "text": format!("  {}", host.tr("state.closed")),
                    "fg": "ansi:red",
                })),
                State::Dropped => title.push(dim(format!("  {}", host.tr("state.dropped")))),
                State::Open | State::Done => {}
            }
            nodes.push(json!({
                "type": "box",
                "id": format!("n{}", s.number),
                "click": true,
                "gap": 4,
                "children": [
                    {"type": "text", "spans": title},
                    {"type": "text", "spans": facts(host, s)},
                ]
            }));
        }
        if let Some(text) = self.error() {
            nodes.push(json!({"type":"text","tone":"error","text":text}));
        } else if nodes.is_empty() && self.waits {
            nodes.push(json!({
                "type": "box",
                "align": "center",
                "children": [muted(host.tr("busy"))]
            }));
        } else if nodes.is_empty() && self.client.is_some() {
            let key = if self.issues { "none.issues" } else { "none" };
            nodes.push(json!({
                "type": "box",
                "align": "center",
                "children": [muted(host.tr(key))]
            }));
        }
        if self.list.next.is_some() {
            nodes.push(json!({
                "type": "box",
                "align": "center",
                "children": [{"type":"button","id":"more","text":host.tr("more")}]
            }));
        }
        nodes
    }

    /// The tabs of a pull request.
    fn pull(&self, open: &Open) -> Value {
        let host = &self.link.host;
        let count = open.files.len().to_string();
        let checks = &open.pull.checks;
        let failed = checks.iter().filter(|c| c.state == Checks::Failed).count();
        let all = match failed {
            0 => (checks.len() + open.pull.waiting.len()).to_string(),
            n => format!("✗ {n}"),
        };
        let titles = [
            host.tr("conversation").to_owned(),
            host.messages().format("files", &[("n", &count)]),
            host.messages().format("checks", &[("n", &all)]),
        ];
        let mut left = MAX_TEXT;
        let mut pages = [Vec::new(), Vec::new(), Vec::new()];
        match open.tab {
            0 => pages[0] = self.conversation(open, &mut left),
            1 => pages[1] = self.files(open, &mut left),
            _ => pages[2] = self.checks(&open.pull),
        }
        // The gap between the paragraphs of a description, or a smaller one between rows.
        let gap = if open.tab == 0 { 12 } else { 8 };
        let children = pages.map(|nodes| json!({"type":"box","gap":gap,"children":nodes}));
        json!({"type":"tabs","id":"tabs","titles":titles,"selected":open.tab,"children":children})
    }

    /// The checks, those that need attention first.
    fn checks(&self, pull: &Pull) -> Vec<Value> {
        let host = &self.link.host;
        let mut buttons = Vec::new();
        for action in [Action::Rerun, Action::Start] {
            if pull.actions.contains(&action) {
                buttons.push(self.button(key(&action), "winc:restart"));
            }
        }
        let mut nodes = Vec::new();
        if !buttons.is_empty() {
            nodes.push(row(buttons));
        }
        if pull.checks.is_empty() && pull.waiting.is_empty() {
            nodes.push(json!({
                "type": "box",
                "align": "center",
                "children": [muted(host.tr("nochecks"))]
            }));
            return nodes;
        }
        let mut groups: Vec<Vec<Value>> = Vec::new();
        if !pull.waiting.is_empty() {
            let waiting = pull
                .waiting
                .iter()
                .map(|(_, name)| {
                    json!({
                        "type": "text",
                        "spans": [
                            {"text": "○ ", "fg": "ansi:yellow", "bold": true},
                            clip(name, MAX_NAME),
                            dim(format!(" · {}", host.tr("waiting"))),
                        ]
                    })
                })
                .collect();
            groups.push(waiting);
        }
        for state in [
            Checks::Failed,
            Checks::Running,
            Checks::Passed,
            Checks::Skipped,
        ] {
            let mut group = Vec::new();
            for (i, check) in pull
                .checks
                .iter()
                .enumerate()
                .filter(|(_, check)| check.state == state)
            {
                let (sign, color) = sign(state);
                let mut name = json!({"text": clip(&check.name, MAX_NAME)});
                if check.url.starts_with("https://") {
                    name["link"] = check.url.as_str().into();
                }
                let mut spans = vec![
                    json!({"text": format!("{sign} "), "fg": color, "bold": true}),
                    name,
                ];
                if let Some(secs) = check.seconds.filter(|s| *s > 0) {
                    spans.push(dim(format!(" · {}", duration(secs))));
                }
                let label = check.label.to_lowercase().replace('_', " ");
                let label = match label.as_str() {
                    "success" | "failure" | "failed" | "error" | "manual" => "",
                    "cancelled" | "canceled" => host.tr("label.cancelled"),
                    "skipped" => host.tr("label.skipped"),
                    "queued" | "pending" | "waiting" | "created" => host.tr("label.queued"),
                    "in progress" | "running" => host.tr("label.running"),
                    label => label,
                };
                if !label.is_empty() {
                    spans.push(dim(format!(" · {label}")));
                }
                if check.required {
                    spans.push(dim(format!(" · {}", host.tr("required"))));
                }
                if check.job.is_some() {
                    spans.push(dim(" · "));
                    spans.push(json!({"text": host.tr("play"), "link": format!("j{i}")}));
                }
                group.push(json!({"type": "text", "spans": spans}));
            }
            if !group.is_empty() {
                groups.push(group);
            }
        }
        for (idx, group) in groups.into_iter().enumerate() {
            if idx > 0 {
                nodes.push(json!({"type": "separator"}));
            }
            nodes.push(json!({"type": "box", "gap": 6, "children": group}));
        }
        nodes
    }

    /// The nodes of a comment, which takes its text from `left`.
    fn comment(&self, comment: &Comment, left: &mut usize) -> Vec<Value> {
        let mut spans = vec![
            json!({"text":clip(&comment.author, MAX_NAME),"bold":true}),
            dim(format!(" · {}", time(&self.link.host, &comment.at))),
        ];
        if let Some(v) = comment.verdict {
            spans.extend([dim(" · "), verdict(&self.link.host, v)]);
        }
        let mut nodes = vec![json!({"type":"text","spans":spans})];
        let body = self.linked(&comment.body, MAX_COMMENT.min(*left));
        *left = left.saturating_sub(body.chars().count());
        if !body.is_empty() {
            nodes.push(json!({"type":"markdown","source":body}));
        }
        nodes
    }

    /// The Markdown in `body`, cut to `max` characters, with links for its references.
    fn linked(&self, body: &str, max: usize) -> String {
        let merges = matches!(self.client, Some(Client::GitLab(_)));
        let mut body = clip(&body.replace("\r\n", "\n"), max);
        if merges && let Some(address) = self.address() {
            body = body.replace("](/uploads/", &format!("]({address}/uploads/"));
        }
        link(&body, merges).trim().to_owned()
    }

    /// The nodes of a description and the comments on it, flat on canvas with hairline dividers.
    fn talk(
        &self,
        body: &str,
        partial: bool,
        comments: &[Comment],
        left: &mut usize,
    ) -> Vec<Value> {
        let host = &self.link.host;
        let body = self.linked(body, MAX_COMMENT);
        let mut nodes = vec![match body.is_empty() {
            true => muted(host.tr("nobody")),
            false => json!({"type":"markdown","source":body}),
        }];
        if partial {
            nodes.push(muted(host.tr("partial")));
        }
        for comment in comments {
            nodes.push(json!({"type":"separator"}));
            nodes.push(json!({"type":"box","gap":6,"children":self.comment(comment, left)}));
        }
        nodes
    }

    fn conversation(&self, open: &Open, left: &mut usize) -> Vec<Value> {
        let host = &self.link.host;
        let pull = &open.pull;
        let mut nodes = self.talk(&pull.body, pull.partial, &pull.comments, left);
        let threads: Vec<Value> = (open.pull.threads.iter().enumerate())
            .filter(|(_, thread)| !thread.resolved)
            .filter_map(|(i, thread)| {
                let first = thread.comments.first()?;
                let line = thread.spot.map(|spot| format!(":{}", spot.line));
                let place = format!("{}{}", thread.path, line.unwrap_or_default());
                if !open.files.iter().any(|file| file.path == thread.path) {
                    let mut card = self.thread(open, i, thread, left);
                    if !place.is_empty()
                        && let Some(children) = card["children"].as_array_mut()
                    {
                        children.insert(
                            0,
                            json!({"type":"text","mono":true,"muted":true,"text":place}),
                        );
                    }
                    return Some(card);
                }
                let mut body = first.body.trim_start();
                while let Some(hidden) = body.strip_prefix("<!--")
                    && let Some((_, after)) = hidden.split_once("-->")
                {
                    body = after.trim_start();
                }
                let body = clip(body.lines().next().unwrap_or_default(), MAX_NAME);
                Some(json!({
                    "type": "box",
                    "id": format!("u{i}"),
                    "click": true,
                    "gap": 3,
                    "children": [
                        {"type":"text","mono":true,"muted":true,"text":place},
                        {"type":"text","spans":[
                            {"text":clip(&first.author, MAX_NAME),"bold":true},
                            dim(format!(" · {body}"))
                        ]}
                    ]
                }))
            })
            .collect();
        if !threads.is_empty() {
            let n = threads.len().to_string();
            nodes.push(json!({"type":"separator"}));
            nodes.push(json!({"type":"heading",
                "text":host.messages().format("unresolved", &[("n", &n)])}));
            for (idx, thread) in threads.into_iter().enumerate() {
                if idx > 0 {
                    nodes.push(json!({"type":"separator"}));
                }
                nodes.push(thread);
            }
        }
        nodes.extend(self.composer(&open.comment, self.verdicts(open)));
        nodes
    }

    fn files(&self, open: &Open, left: &mut usize) -> Vec<Value> {
        let host = &self.link.host;
        let viewed = open.files.iter().filter(|f| f.viewed).count();
        let (n, all) = (viewed.to_string(), open.files.len().to_string());
        let text = (host.messages()).format("viewed", &[("n", &n), ("all", &all)]);
        let value = viewed as f64 / open.files.len().max(1) as f64;
        let mut nodes = vec![json!({"type":"progress","value":value,"text":text})];
        if open.more {
            nodes.push(muted(host.tr("morefiles")));
        }
        let mut rows = Vec::new();
        for (i, file) in open.files.iter().enumerate() {
            let shown = open.file == Some(i);
            let (folder, name) = match file.path.rsplit_once('/') {
                Some((dir, name)) => (dir, name),
                None => ("", file.path.as_str()),
            };
            let color = match file.status {
                'A' => "ansi:green",
                'D' => "ansi:red",
                'R' => "ansi:blue",
                _ => "ansi:yellow",
            };
            let mut spans = vec![
                json!({"text":format!("{}  ", file.status),"fg":color,"bold":true}),
                json!({"text":name,"bold":true}),
            ];
            if file.added > 0 {
                spans.push(json!({"text":format!("  +{}", file.added),"fg":"ansi:green"}));
            }
            if file.removed > 0 {
                spans.push(json!({"text":format!("  −{}", file.removed),"fg":"ansi:red"}));
            }
            if !folder.is_empty() {
                spans.push(dim(format!("  {folder}")));
            }
            if file.old_path != file.path {
                spans.push(dim(format!("  ← {}", file.old_path)));
            }
            let threads = |resolved: bool| {
                (open.pull.threads.iter())
                    .filter(|t| t.path == file.path && t.resolved == resolved)
                    .count()
            };
            let (unresolved, resolved) = (threads(false), threads(true));
            if unresolved + resolved > 0 {
                let (n, all) = (unresolved.to_string(), (unresolved + resolved).to_string());
                let key = if unresolved > 0 {
                    "threads"
                } else {
                    "threads.done"
                };
                let text = (host.messages()).format(key, &[("n", &n), ("all", &all)]);
                spans.push(dim(" · "));
                spans.push(match unresolved {
                    0 => dim(text),
                    _ => json!({"text":text,"fg":"ansi:yellow"}),
                });
            }
            if file.viewed {
                spans.push(dim(" · "));
                spans.push(
                    json!({"text": format!("✓ {}", host.tr("view.tip")), "fg": "ansi:green"}),
                );
            }
            let chevron = if shown {
                "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 14 20' fill='none' \
                 stroke='currentColor' stroke-opacity='.65' stroke-width='1.5' \
                 stroke-linecap='round' stroke-linejoin='round'><path d='M3.5 8.25L7 11.75L10.5 8.25'/></svg>"
            } else {
                "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 14 20' fill='none' \
                 stroke='currentColor' stroke-opacity='.45' stroke-width='1.5' \
                 stroke-linecap='round' stroke-linejoin='round'><path d='M5 6.5L8.5 10L5 13.5'/></svg>"
            };
            rows.push(json!({
                "type": "box",
                "direction": "row",
                "gap": 6,
                "id": format!("f{i}"),
                "click": true,
                "selected": shown,
                "children": [
                    {"type": "svg", "source": chevron, "width": 14, "height": 20},
                    {"type": "text", "muted": file.viewed, "spans": spans}
                ]
            }));
            if shown {
                let diff = self.patch(open, i, file, left);
                rows.push(
                    json!({"type":"box","id":"patch","style":"card","gap":10,"children":diff}),
                );
            }
        }
        nodes.push(json!({"type":"box","gap":2,"children":rows}));
        nodes
    }

    /// The field for a comment on a line or a reply.
    fn field(&self, open: &Open) -> Value {
        let host = &self.link.host;
        let send = match open.target {
            Some(Target::Thread(_)) => "reply",
            _ => "comment",
        };
        let nodes = vec![
            json!({"type":"input","id":format!("draft{}", self.sent[1]),"multiline":true,
                "value":open.draft,"placeholder":host.tr("write")}),
            row(vec![
                json!({"type":"box"}),
                json!({"type":"button","id":"cancel","text":host.tr("cancel")}),
                json!({"type":"button","id":"post","primary":true,"text":host.tr(send)}),
            ]),
        ];
        json!({"type":"box","id":"field","gap":8,"children":nodes})
    }

    fn thread(&self, open: &Open, i: usize, thread: &Thread, left: &mut usize) -> Value {
        let host = &self.link.host;
        let mut nodes = Vec::new();
        for (key, shown) in [("outdated", thread.outdated), ("resolved", thread.resolved)] {
            if shown {
                nodes.push(muted(host.tr(key)));
            }
        }
        for comment in &thread.comments {
            nodes.extend(self.comment(comment, left));
        }
        if open.target == Some(Target::Thread(i)) {
            nodes.push(json!({"type":"separator"}));
            nodes.push(self.field(open));
        } else {
            let mut buttons = Vec::new();
            if thread.replies {
                buttons.push(json!({"type":"button","id":format!("t{i}"),"text":host.tr("reply")}));
            }
            if thread.resolves {
                let key = if thread.resolved {
                    "unresolve"
                } else {
                    "resolve"
                };
                buttons.push(json!({"type":"button","id":format!("s{i}"),"text":host.tr(key)}));
            }
            if !buttons.is_empty() {
                nodes.push(row(buttons));
            }
        }
        json!({"type":"box","id":format!("k{i}"),"style":"card","gap":8,"children":nodes})
    }

    /// The diff of `file` with its threads between the lines.
    fn patch(&self, open: &Open, file_index: usize, file: &File, left: &mut usize) -> Vec<Value> {
        let host = &self.link.host;
        let mut nodes = Vec::new();
        let lines = patch::lines(file.patch.as_deref().unwrap_or_default());
        let shown = &lines[..lines.len().min(MAX_LINES)];
        let mut threads: HashMap<Option<usize>, Vec<(usize, &Thread)>> = HashMap::new();
        for (i, thread) in open.pull.threads.iter().enumerate() {
            if thread.path == file.path {
                let line =
                    (thread.spot).and_then(|spot| shown.iter().position(|line| is_at(line, spot)));
                threads.entry(line).or_default().push((i, thread));
            }
        }
        let mut place = |line: Option<usize>, nodes: &mut Vec<Value>| {
            for (i, thread) in threads.remove(&line).unwrap_or_default() {
                nodes.push(self.thread(open, i, thread, left));
            }
        };
        place(None, &mut nodes);
        let moved = file.status == 'R' && file.added + file.removed == 0;
        if file.patch.is_none() && !moved {
            nodes.push(muted(host.tr("nopatch")));
        }
        let last = lines.iter().filter_map(|line| line.new.max(line.old)).max();
        let width = last.unwrap_or_default().to_string().len();
        let mut spans: Vec<Value> = Vec::new();
        let mut links = 0;
        for (i, line) in shown.iter().enumerate() {
            let break_ = if spans.is_empty() { "" } else { "\n" };
            let text = format!(" {}", expand(line.text));
            if line.kind == Kind::Hunk {
                let text = format!("{break_}{}", line.text);
                spans.push(json!({"text":text,"fg":"ansi:cyan","dim":true}));
            } else {
                let link = format!("l{i}");
                let blank = " ".repeat(width + 1);
                let (before, number, after) = match (line.old, line.new) {
                    (Some(old), None) => (String::new(), old, blank.as_str()),
                    (old, new) => {
                        let old = old.map_or(blank, |old| format!("{old:>width$} "));
                        (old, new.unwrap_or_default(), "")
                    }
                };
                let number = number.to_string();
                let pad = " ".repeat(width - number.len());
                spans.push(dim(format!("{break_}{before}{pad}")));
                spans.push(json!({"text":number,"fg":"ansi:brightBlack","link":link}));
                spans.push(dim(format!("{after} │")));
                spans.push(match line.kind {
                    Kind::Added => json!({"text":text,"fg":"ansi:green"}),
                    Kind::Removed => json!({"text":text,"fg":"ansi:red"}),
                    _ => json!(text),
                });
                links += 1;
            }
            let mut below = Vec::new();
            place(Some(i), &mut below);
            if open.target == Some(Target::Line(i)) {
                below.push(json!({"type":"box","style":"card","children":[self.field(open)]}));
            }
            if !below.is_empty() || links == CHUNK || i + 1 == shown.len() {
                let spans = std::mem::take(&mut spans);
                nodes.push(json!({"type":"text","mono":true,"spans":spans}));
                nodes.append(&mut below);
                links = 0;
            }
        }
        if file.cut || shown.len() < lines.len() {
            nodes.push(muted(host.tr("cut")));
        }
        nodes.push(json!({"type":"separator"}));
        nodes.push(row(vec![
            json!({"type":"checkbox","id":format!("v{file_index}"),"label":host.tr("view.tip"),
                "value":file.viewed}),
            json!({"type":"box"}),
            self.button("diff", "winc:diff"),
            json!({"type":"button","id":"next","primary":true,"text":host.tr("next")}),
        ]));
        nodes
    }
}
