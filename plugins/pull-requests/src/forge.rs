//! What GitHub and GitLab have in common: repositories, pull requests and the program that
//! reaches them.

use crate::{github, gitlab};
use serde_json::{Value, json};
use std::time::Duration;
use winc_plugin::Host;

/// How long a program may run, in seconds.
const TIMEOUT: u64 = 60;
/// How long a server needs to find out whether a pull request can be merged. The first question
/// starts that.
pub const MERGEABLE: Duration = Duration::from_secs(2);
/// Characters kept of the message of a program that failed.
const MAX_REASON: usize = 1000;
/// Characters kept of the patch of a file.
pub const MAX_PATCH: usize = 60_000;
/// Files read of a pull request.
pub const MAX_FILES: usize = 700;

/// `text` cut to `max` characters.
pub fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// `text` as one part of a path or a query.
pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

pub fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

#[derive(Clone, PartialEq, Eq)]
pub struct Repo {
    pub host: String,
    /// The owner and the name. GitLab groups can add more parts.
    pub path: String,
}

impl Repo {
    /// Reads the address of a remote or of a web page.
    pub fn parse(address: &str) -> Option<Self> {
        let address = address.trim();
        let (host, path) = match address.split_once("://") {
            Some(("https" | "http" | "ssh" | "git", rest)) => rest.split_once('/')?,
            Some(_) => return None,
            None => address.split_once(':')?,
        };
        let host = host.rsplit('@').next()?;
        let host = match address.starts_with("http") {
            true => host,
            false => host.split(':').next()?,
        };
        let host = match host {
            "ssh.github.com" | "www.github.com" => "github.com",
            "altssh.gitlab.com" => "gitlab.com",
            host if host.starts_with("github.com-") => "github.com",
            host => host,
        };
        let path = path.trim_matches('/').split("/-/").next()?;
        let path = match path.match_indices('/').nth(1) {
            Some((end, _)) if host == "github.com" => &path[..end],
            _ => path,
        };
        let path = path.strip_suffix(".git").unwrap_or(path);
        let plain = |text: &str, more: &str| {
            !text.is_empty()
                && !text.starts_with('-')
                && (text.chars()).all(|c| c.is_ascii_alphanumeric() || more.contains(c))
        };
        let host_name = host.split(':').next().unwrap_or_default();
        let valid_host = plain(host, "-.:")
            && !host_name.is_empty()
            && !host_name.starts_with('.')
            && !host_name.ends_with('.')
            && !host.starts_with('.')
            && !host.ends_with('.')
            && !host.contains("..");
        let mut segment_count = 0usize;
        let valid_path = plain(path, "-._/~+")
            && path.split('/').all(|segment| {
                segment_count += 1;
                !segment.is_empty() && segment != "." && segment != ".."
            })
            && segment_count >= 2;
        (valid_host && valid_path).then(|| Self {
            host: host.to_owned(),
            path: path.to_owned(),
        })
    }

    /// The repositories in the output of `git remote -v`, the one that forks point to first.
    pub fn remotes(output: &str) -> Vec<Self> {
        let mut found: Vec<(&str, Self)> = Vec::new();
        for line in output.lines().filter(|line| line.ends_with("(fetch)")) {
            let mut words = line.split_whitespace();
            if let (Some(name), Some(address)) = (words.next(), words.next())
                && let Some(repo) = Self::parse(address)
                && !found.iter().any(|(_, known)| *known == repo)
            {
                found.push((name, repo));
            }
        }
        found.sort_by_key(|(name, _)| match *name {
            "upstream" => 0,
            "origin" => 1,
            _ => 2,
        });
        found.into_iter().map(|(_, repo)| repo).collect()
    }
}

/// What a program printed.
pub struct Output {
    pub ok: bool,
    pub stdout: String,
    stderr: String,
    truncated: bool,
}

impl Output {
    /// The output, or why the program failed.
    pub fn check(self, host: &Host) -> Result<String, String> {
        if self.ok && self.truncated {
            return Err(host.tr("toolarge").to_owned());
        }
        if self.ok {
            return Ok(self.stdout);
        }
        let reason = [&self.stderr, &self.stdout]
            .map(|text| text.trim())
            .into_iter()
            .find(|text| !text.is_empty());
        Err(clip(reason.unwrap_or(host.tr("failed")), MAX_REASON))
    }

    pub fn json(self, host: &Host) -> Result<Value, String> {
        let text = self.check(host)?;
        serde_json::from_str(&text).map_err(|_| host.tr("failed").to_owned())
    }
}

/// Runs a program in the workspace.
pub fn run(host: &Host, argv: &[&str], stdin: &str) -> Result<Output, String> {
    let params = json!({"argv":argv,"stdin":stdin,"timeout":TIMEOUT});
    let wait = Duration::from_secs(TIMEOUT + 10);
    let reply = host
        .request("winc/run", params, wait, &Default::default())
        .map_err(|e| {
            let reason = text(&e.to_value(host.messages())["message"]);
            (host.messages()).format("norun", &[("program", argv[0]), ("reason", &reason)])
        })?;
    if reply["timedOut"] == true {
        return Err(host.tr("timeout").to_owned());
    }
    Ok(Output {
        ok: reply["code"] == 0,
        stdout: text(&reply["stdout"]),
        stderr: text(&reply["stderr"]),
        truncated: reply["stdoutTruncated"] == true,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Approved,
    Changes,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Checks {
    Passed,
    Failed,
    Running,
    /// Skipped or without a result that matters.
    Skipped,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Open,
    Draft,
    Merged,
    Closed,
    /// An issue that was closed as completed.
    Done,
    /// An issue that was closed without being completed.
    Dropped,
}

/// Which pull requests or issues the list shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Open,
    /// Waiting for a review of the user.
    Review,
    Assigned,
    Mine,
    Merged,
    Closed,
}

impl Filter {
    pub const PULLS: [Self; 5] = [
        Self::Open,
        Self::Review,
        Self::Mine,
        Self::Merged,
        Self::Closed,
    ];
    pub const ISSUES: [Self; 4] = [Self::Open, Self::Assigned, Self::Mine, Self::Closed];
}

/// A pull request or an issue in the list.
#[derive(Clone)]
pub struct Summary {
    /// What the platform writes before the number.
    pub sign: char,
    pub number: u64,
    pub title: String,
    pub author: String,
    pub state: State,
    pub updated: String,
    pub from: String,
    pub to: String,
    /// Whether `to` is the default branch of the repository.
    pub usual: bool,
    pub comments: u64,
    pub verdict: Option<Verdict>,
    pub checks: Option<Checks>,
    pub labels: Vec<String>,
}

impl Summary {
    /// The number as the platform writes it, such as `#12`.
    pub fn name(&self) -> String {
        format!("{}{}", self.sign, self.number)
    }
}

#[derive(Clone, Default)]
pub struct List {
    pub entries: Vec<Summary>,
    /// How to ask for the following entries.
    pub next: Option<String>,
}

pub struct Comment {
    pub author: String,
    pub at: String,
    pub body: String,
    pub verdict: Option<Verdict>,
}

/// A place in a diff.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    /// Whether `line` counts in the old file.
    pub old: bool,
    pub line: u64,
}

/// Comments on the code.
pub struct Thread {
    /// What the resolved mark refers to.
    pub node: String,
    /// What a reply refers to.
    pub id: String,
    /// Empty when the thread is not about a file.
    pub path: String,
    /// `None` when the code has changed since or the thread is about the whole file.
    pub spot: Option<Spot>,
    pub outdated: bool,
    pub resolved: bool,
    pub replies: bool,
    pub resolves: bool,
    pub comments: Vec<Comment>,
}

/// A check of the latest commit.
pub struct Check {
    pub name: String,
    pub state: Checks,
    /// What the server calls the state.
    pub label: String,
    pub url: String,
    pub required: bool,
    pub seconds: Option<i64>,
    /// The run that holds the check.
    pub run: Option<String>,
    /// The address that starts the job, when it waits for that.
    pub job: Option<String>,
}

/// The ways to merge.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Merge,
    Squash,
    Rebase,
}

/// Whether and how the user can merge.
pub struct Merge {
    /// The locale key that describes what merging waits for.
    pub status: &'static str,
    pub ready: bool,
    /// Whether the user can merge now, and once everything required has passed.
    pub now: bool,
    pub later: bool,
    /// The methods that the repository allows, the usual one first.
    pub methods: Vec<Method>,
}

/// A change of a pull request or an issue.
#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    Merge {
        method: Method,
        later: bool,
    },
    /// Stops a merge that waits for the requirements.
    Unschedule,
    Close,
    /// Closes an issue without it being completed.
    Drop,
    Reopen,
    Draft,
    Ready,
    /// Brings the source branch up to date with the target branch.
    Update,
    Rerun,
    /// Lets the workflows of a fork run.
    Allow,
    /// Starts a pipeline.
    Start,
    /// Starts a manual job.
    Play(String),
    Resolve {
        thread: String,
        resolved: bool,
    },
}

pub struct Pull {
    pub summary: Summary,
    /// The identifier that GitHub's mutations use.
    pub id: String,
    pub url: String,
    pub body: String,
    /// Whether the user can approve it and request changes.
    pub approves: bool,
    pub requests: bool,
    pub merge: Merge,
    pub checks: Vec<Check>,
    /// The workflow runs that wait for an approval, by identifier and name.
    pub waiting: Vec<(String, String)>,
    /// The changes the user can make, apart from merging.
    pub actions: Vec<Action>,
    /// The commits of a diff. `start` is the tip of the target branch.
    pub base: String,
    pub start: String,
    pub head: String,
    pub comments: Vec<Comment>,
    pub threads: Vec<Thread>,
    /// Whether some comments or threads were not read.
    pub partial: bool,
}

pub struct Issue {
    pub summary: Summary,
    pub url: String,
    pub body: String,
    pub assignees: Vec<String>,
    pub milestone: String,
    /// The changes the user can make.
    pub actions: Vec<Action>,
    pub comments: Vec<Comment>,
    /// Whether some comments were not read.
    pub partial: bool,
}

pub struct File {
    pub path: String,
    pub old_path: String,
    /// `A`, `D`, `M` or `R`.
    pub status: char,
    pub added: u64,
    pub removed: u64,
    /// `None` for a binary or very large file.
    pub patch: Option<String>,
    pub cut: bool,
    pub viewed: bool,
}

/// A comment on a line, with its numbers in both files.
pub struct Place<'a> {
    pub file: &'a File,
    pub old: Option<u64>,
    pub new: Option<u64>,
}

pub enum Client {
    GitHub(github::Client),
    GitLab(gitlab::Client),
}

impl Client {
    pub fn new(host: &Host, repo: Repo) -> Result<Self, String> {
        let github = repo.host == "github.com"
            || !repo.host.contains("gitlab")
                && run(
                    host,
                    &["gh", "auth", "status", &format!("--hostname={}", repo.host)],
                    "",
                )
                .is_ok_and(|output| output.ok);
        Ok(match github {
            true => Self::GitHub(github::Client::new(host, repo)?),
            false => Self::GitLab(gitlab::Client::new(host, repo)?),
        })
    }

    pub fn list(&self, filter: Filter, search: &str, after: Option<&str>) -> Result<List, String> {
        match self {
            Self::GitHub(client) => client.list(filter, search, after),
            Self::GitLab(client) => client.list(filter, search, after),
        }
    }

    pub fn pull(&self, number: u64) -> Result<Pull, String> {
        match self {
            Self::GitHub(client) => client.pull(number),
            Self::GitLab(client) => client.pull(number),
        }
    }

    pub fn issues(
        &self,
        filter: Filter,
        search: &str,
        after: Option<&str>,
    ) -> Result<List, String> {
        match self {
            Self::GitHub(client) => client.issues(filter, search, after),
            Self::GitLab(client) => client.issues(filter, search, after),
        }
    }

    /// The issue `number`, or `None` when that is a pull request.
    pub fn issue(&self, number: u64) -> Result<Option<Issue>, String> {
        match self {
            Self::GitHub(client) => client.issue(number),
            Self::GitLab(client) => client.issue(number).map(Some),
        }
    }

    pub fn act_on_issue(&self, number: u64, action: &Action) -> Result<(), String> {
        match self {
            Self::GitHub(client) => client.act_on_issue(number, action),
            Self::GitLab(client) => client.act_on_issue(number, action),
        }
    }

    pub fn comment_on_issue(&self, number: u64, body: &str) -> Result<(), String> {
        match self {
            Self::GitHub(client) => client.comment(number, body),
            Self::GitLab(client) => client.comment_on_issue(number, body),
        }
    }

    /// The path of the page that creates an issue, below the address of the repository.
    pub fn new_issue(&self) -> &'static str {
        match self {
            Self::GitHub(_) => "issues/new/choose",
            Self::GitLab(_) => "-/issues/new",
        }
    }

    /// The changed files and whether some were left out.
    pub fn files(&self, number: u64) -> Result<(Vec<File>, bool), String> {
        match self {
            Self::GitHub(client) => client.files(number),
            Self::GitLab(client) => client.files(number),
        }
    }

    /// The text of `path` in `commit`.
    pub fn content(&self, path: &str, commit: &str) -> Result<String, String> {
        match self {
            Self::GitHub(client) => client.content(path, commit),
            Self::GitLab(client) => client.content(path, commit),
        }
    }

    /// The commit that the diff of `pull` starts from.
    pub fn base(&self, pull: &Pull) -> Result<String, String> {
        match self {
            Self::GitHub(client) => client.base(pull),
            Self::GitLab(_) => Ok(pull.base.clone()),
        }
    }

    pub fn act(&self, pull: &Pull, action: &Action) -> Result<(), String> {
        match self {
            Self::GitHub(client) => client.act(pull, action),
            Self::GitLab(client) => client.act(pull, action),
        }
    }

    pub fn comment(&self, pull: &Pull, body: &str) -> Result<(), String> {
        match self {
            Self::GitHub(client) => client.comment(pull.summary.number, body),
            Self::GitLab(client) => client.comment(pull, body),
        }
    }

    pub fn review(&self, pull: &Pull, verdict: Verdict, body: &str) -> Result<(), String> {
        match self {
            Self::GitHub(client) => client.review(pull, verdict, body),
            Self::GitLab(client) => client.review(pull, verdict, body),
        }
    }

    pub fn comment_on(&self, pull: &Pull, place: &Place, body: &str) -> Result<(), String> {
        match self {
            Self::GitHub(client) => client.comment_on(pull, place, body),
            Self::GitLab(client) => client.comment_on(pull, place, body),
        }
    }

    pub fn reply(&self, pull: &Pull, thread: &str, body: &str) -> Result<(), String> {
        match self {
            Self::GitHub(client) => client.reply(pull, thread, body),
            Self::GitLab(client) => client.reply(pull, thread, body),
        }
    }

    /// Stores the viewed mark of a file. GitLab has no way to do that.
    pub fn view(&self, pull: &Pull, path: &str, viewed: bool) -> Result<(), String> {
        match self {
            Self::GitHub(client) => client.view(pull, path, viewed),
            Self::GitLab(_) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rejects_path_traversal_and_invalid_segments() {
        assert!(Repo::parse("https://github.com/owner/repo").is_some());
        assert!(Repo::parse("git@github.com:owner/repo.git").is_some());
        assert!(Repo::parse("https://gitlab.com/group/sub/repo/-/merge_requests/1").is_some());

        assert!(Repo::parse("https://../owner/repo").is_none());
        assert!(Repo::parse("https://./owner/repo").is_none());
        assert!(Repo::parse("https://.example.com/owner/repo").is_none());
        assert!(Repo::parse("https://example.com./owner/repo").is_none());
        assert!(Repo::parse("https://a..b/owner/repo").is_none());
        assert!(Repo::parse("https://github.com/owner/..").is_none());
        assert!(Repo::parse("https://github.com/../repo").is_none());
        assert!(Repo::parse("https://github.com/owner/.").is_none());
        assert!(Repo::parse("https://github.com/owner//repo").is_none());
        assert!(Repo::parse("https://gitlab.com/group/../repo").is_none());
        assert!(Repo::parse("https://github.com/owner/...git").is_none());
    }
}
