//! GitLab through `glab api`.

use crate::forge::{
    Action, Check, Checks, Comment, File, Filter, Issue, List, MAX_FILES, MAX_PATCH, MERGEABLE,
    Merge, Method, Output, Place, Pull, Repo, Spot, State, Summary, Thread, Verdict, encode, items,
    run, text,
};
use crate::patch;
use serde_json::{Value, json};
use std::thread;
use winc_plugin::Host;

const PULLS: usize = 30;
const FILES: usize = 20;
const DISCUSSIONS: usize = 100;
const NOTES: usize = 100;
const JOBS: usize = 100;
/// Pages of discussions read of a merge request.
const MAX_PAGES: usize = 10;

pub struct Client {
    host: Host,
    repo: Repo,
    /// The name of the user.
    user: String,
    /// The default branch.
    branch: String,
    /// Whether the project requires, allows or forbids squashing.
    squash: String,
}

/// Reads the state of a pipeline or a job.
fn checks(status: &str) -> Checks {
    match status {
        "success" => Checks::Passed,
        "failed" | "canceled" => Checks::Failed,
        "skipped" | "manual" => Checks::Skipped,
        _ => Checks::Running,
    }
}

/// Reads a job of the project at `path`.
fn check(v: &Value, path: &str) -> Check {
    let status = text(&v["status"]);
    let state = match checks(&status) {
        Checks::Failed if v["allow_failure"] == true => Checks::Skipped,
        state => state,
    };
    Check {
        name: format!("{} / {}", text(&v["stage"]), text(&v["name"])),
        state,
        url: text(&v["web_url"]),
        required: false,
        seconds: v["duration"].as_f64().map(|seconds| seconds as i64),
        run: None,
        job: (status == "manual").then(|| format!("{path}/jobs/{}/play", v["id"])),
        label: status,
    }
}

/// Reads whether the merge request can be merged.
fn merge(v: &Value, squash: &str) -> Merge {
    let status = match v["detailed_merge_status"].as_str().unwrap_or_default() {
        _ if v["merge_when_pipeline_succeeds"] == true => "merge.scheduled",
        "mergeable" => "merge.ready",
        "conflict" => "merge.conflicts",
        "draft_status" => "merge.draft",
        "need_rebase" => "merge.behind",
        "ci_must_pass" | "ci_still_running" => "merge.ci",
        "discussions_not_resolved" => "merge.discussions",
        "not_approved" | "requested_changes" => "merge.approval",
        "checking" | "unchecked" | "preparing" | "approvals_syncing" => "merge.checking",
        _ => "merge.blocked",
    };
    let can = v["user"]["can_merge"] == true && v["state"] == "opened";
    let running = v["head_pipeline"]["status"].as_str().map(checks) == Some(Checks::Running);
    let waits = match status {
        "merge.ci" | "merge.approval" | "merge.discussions" => true,
        "merge.ready" => running,
        _ => false,
    };
    let methods = match squash {
        "always" => vec![Method::Squash],
        "never" => vec![Method::Merge],
        _ if v["squash_on_merge"] == true => vec![Method::Squash, Method::Merge],
        _ => vec![Method::Merge, Method::Squash],
    };
    Merge {
        status,
        ready: status == "merge.ready",
        now: can && status == "merge.ready",
        later: can && waits,
        methods,
    }
}

fn summary(v: &Value, branch: &str) -> Summary {
    Summary {
        sign: '!',
        number: v["iid"].as_u64().unwrap_or_default(),
        title: text(&v["title"]),
        author: text(&v["author"]["username"]),
        state: match v["state"].as_str() {
            Some("merged") => State::Merged,
            Some("closed" | "locked") => State::Closed,
            _ if v["draft"] == true => State::Draft,
            _ => State::Open,
        },
        updated: text(&v["updated_at"]),
        from: text(&v["source_branch"]),
        to: text(&v["target_branch"]),
        usual: v["target_branch"] == branch,
        comments: v["user_notes_count"].as_u64().unwrap_or_default(),
        verdict: None,
        checks: v["head_pipeline"]["status"].as_str().map(checks),
        labels: items(&v["labels"]).map(text).collect(),
    }
}

fn topic(v: &Value) -> Summary {
    Summary {
        state: match v["state"] == "closed" {
            true => State::Done,
            false => State::Open,
        },
        sign: '#',
        usual: true,
        ..summary(v, "")
    }
}

fn comment(note: &Value) -> Comment {
    Comment {
        author: text(&note["author"]["username"]),
        at: text(&note["created_at"]),
        body: text(&note["body"]),
        verdict: None,
    }
}

/// The comment for a note that GitLab wrote about a review. Other such notes are left out.
fn system(note: &Value) -> Option<Comment> {
    let verdict = match note["body"].as_str()? {
        "approved this merge request" => Verdict::Approved,
        "requested changes" => Verdict::Changes,
        _ => return None,
    };
    Some(Comment {
        body: String::new(),
        verdict: Some(verdict),
        ..comment(note)
    })
}

impl Client {
    pub fn new(host: &Host, repo: Repo) -> Result<Self, String> {
        let mut client = Self {
            host: host.clone(),
            repo,
            user: String::new(),
            branch: String::new(),
            squash: String::new(),
        };
        client.user = text(&client.get("user")?["username"]);
        let project = format!("projects/{}", encode(&client.repo.path));
        let project = client.get(&project)?;
        client.branch = text(&project["default_branch"]);
        client.squash = text(&project["squash_option"]);
        // A moved project takes changes only under its new path.
        client.repo.path = text(&project["path_with_namespace"]);
        Ok(client)
    }

    /// Asks for `path`, or sends the body of `change` to it with the method it names.
    fn api(&self, path: &str, change: Option<(&str, Value)>) -> Result<Output, String> {
        let host = self.repo.host.split(':').next().unwrap_or_default();
        let hostname = format!("--hostname={host}");
        let mut argv = vec!["glab", "api", &hostname];
        let method = change.as_ref().map(|(name, _)| format!("--method={name}"));
        if let Some(method) = &method {
            argv.extend([
                method,
                "--header=Content-Type: application/json",
                "--input=-",
            ]);
        }
        argv.push(path);
        let stdin = change.map(|(_, body)| body.to_string()).unwrap_or_default();
        run(&self.host, &argv, &stdin)
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        self.api(path, None)?.json(&self.host)
    }

    /// The address of `path` in the project.
    fn at(&self, path: &str) -> String {
        format!("projects/{}/{path}", encode(&self.repo.path))
    }

    fn send(&self, method: &str, path: &str, body: Value) -> Result<(), String> {
        self.api(path, Some((method, body)))?
            .check(&self.host)
            .map(drop)
    }

    /// The address of `path` in the merge request.
    fn of(&self, pull: &Pull, path: &str) -> String {
        self.at(&format!("merge_requests/{}{path}", pull.summary.number))
    }

    fn post(&self, pull: &Pull, path: &str, body: Value) -> Result<(), String> {
        self.send("POST", &self.of(pull, &format!("/{path}")), body)
    }

    /// Runs the mutation `name` with `input` and the fields that name the merge request.
    fn mutate(&self, pull: &Pull, name: &str, mut input: Value) -> Result<(), String> {
        input["projectPath"] = self.repo.path.as_str().into();
        input["iid"] = pull.summary.number.to_string().into();
        let mut kind = name.to_owned();
        kind[..1].make_ascii_uppercase();
        let query = format!("mutation($input:{kind}Input!){{{name}(input:$input){{errors}}}}");
        let body = json!({"query":query,"variables":{"input":input}});
        let reply = self
            .api("graphql", Some(("POST", body)))?
            .json(&self.host)?;
        let failed = items(&reply["data"][name]["errors"])
            .chain(items(&reply["errors"]).map(|e| &e["message"]))
            .next();
        failed.map_or(Ok(()), |reason| Err(text(reason)))
    }

    /// Whether the user has each of the `rights` to the `kind` with `number`.
    fn rights<const N: usize>(&self, kind: &str, number: u64, rights: [&str; N]) -> [bool; N] {
        let query = format!(
            "query($path:ID!,$iid:String!){{project(fullPath:$path){{
              {kind}(iid:$iid){{userPermissions{{{}}}}}}}}}",
            rights.join(" ")
        );
        let variables = json!({"path":self.repo.path,"iid":number.to_string()});
        let body = json!({"query":query,"variables":variables});
        let reply = (self.api("graphql", Some(("POST", body))))
            .and_then(|output| output.json(&self.host))
            .unwrap_or_default();
        let found = &reply["data"]["project"][kind]["userPermissions"];
        rights.map(|right| found[right] == true)
    }

    pub fn list(&self, filter: Filter, search: &str, after: Option<&str>) -> Result<List, String> {
        let page = after.and_then(|page| page.parse().ok()).unwrap_or(1);
        let mut path =
            format!("merge_requests?order_by=updated_at&per_page={PULLS}&page={page}&state=");
        path += &match filter {
            Filter::Open | Filter::Assigned => "opened".to_owned(),
            Filter::Review => format!("opened&reviewer_username={}", encode(&self.user)),
            Filter::Mine => format!("opened&author_username={}", encode(&self.user)),
            Filter::Merged => "merged".to_owned(),
            Filter::Closed => "closed".to_owned(),
        };
        self.search(path, search, page, |v| summary(v, &self.branch))
    }

    pub fn issues(
        &self,
        filter: Filter,
        search: &str,
        after: Option<&str>,
    ) -> Result<List, String> {
        let page = after.and_then(|page| page.parse().ok()).unwrap_or(1);
        let mut path = format!("issues?order_by=updated_at&per_page={PULLS}&page={page}&state=");
        path += &match filter {
            Filter::Assigned => format!("opened&assignee_username={}", encode(&self.user)),
            Filter::Mine => format!("opened&author_username={}", encode(&self.user)),
            Filter::Closed | Filter::Merged => "closed".to_owned(),
            Filter::Open | Filter::Review => "opened".to_owned(),
        };
        self.search(path, search, page, topic)
    }

    /// Reads the page `page` of the list at `path`.
    fn search(
        &self,
        mut path: String,
        search: &str,
        page: usize,
        read: impl Fn(&Value) -> Summary,
    ) -> Result<List, String> {
        if !search.is_empty() {
            path += &format!("&search={}", encode(search));
        }
        let found = self.get(&self.at(&path))?;
        let entries: Vec<Summary> = items(&found).map(read).collect();
        Ok(List {
            next: (entries.len() == PULLS).then(|| (page + 1).to_string()),
            entries,
        })
    }

    pub fn issue(&self, number: u64) -> Result<Issue, String> {
        let path = self.at(&format!("issues/{number}"));
        let notes = format!(
            "{path}/notes?order_by=created_at&sort=desc&activity_filter=only_comments&per_page={NOTES}"
        );
        let (v, rights, notes) = thread::scope(|scope| {
            let v = scope.spawn(|| self.get(&path));
            let rights = scope.spawn(|| self.rights("issue", number, ["updateIssue"]));
            let notes = self.get(&notes);
            (v.join(), rights.join(), notes)
        });
        let v = v.map_err(|_| self.host.tr("failed").to_owned())??;
        let [writes] = rights.unwrap_or_default();
        let notes = notes?;
        let summary = topic(&v);
        let assignees: Vec<String> = items(&v["assignees"])
            .map(|user| text(&user["username"]))
            .collect();
        let action = match summary.state {
            State::Open => Action::Close,
            _ => Action::Reopen,
        };
        let mut comments: Vec<Comment> = items(&notes)
            .filter(|note| note["system"] != true)
            .map(comment)
            .collect();
        comments.reverse();
        Ok(Issue {
            summary,
            url: text(&v["web_url"]),
            body: text(&v["description"]),
            assignees,
            milestone: text(&v["milestone"]["title"]),
            actions: writes.then_some(action).into_iter().collect(),
            comments,
            partial: items(&notes).count() == NOTES,
        })
    }

    pub fn act_on_issue(&self, number: u64, action: &Action) -> Result<(), String> {
        let event = match action {
            Action::Close => "close",
            Action::Reopen => "reopen",
            _ => return Ok(()),
        };
        let path = self.at(&format!("issues/{number}"));
        self.send("PUT", &path, json!({"state_event":event}))
    }

    pub fn comment_on_issue(&self, number: u64, body: &str) -> Result<(), String> {
        let path = self.at(&format!("issues/{number}/notes"));
        self.send("POST", &path, json!({"body":body}))
    }

    pub fn pull(&self, number: u64) -> Result<Pull, String> {
        let path = self.at(&format!("merge_requests/{number}"));
        let rights = ["updateMergeRequest", "canApprove"];
        let (v, rights, discussions) = thread::scope(|scope| {
            let v = scope.spawn(|| self.get(&path));
            let rights = scope.spawn(|| self.rights("mergeRequest", number, rights));
            let discussions = self.discussions(number);
            (v.join(), rights.join(), discussions)
        });
        let mut v = v.map_err(|_| self.host.tr("failed").to_owned())??;
        let [writes, approves] = rights.unwrap_or_default();
        let status = v["detailed_merge_status"].as_str();
        if v["user"]["can_merge"] == true && matches!(status, Some("unchecked" | "checking")) {
            thread::sleep(MERGEABLE);
            v = self.get(&path)?;
        }
        let (discussions, partial) = discussions?;
        let commits = &v["diff_refs"];
        let (mut comments, mut threads) = (Vec::new(), Vec::new());
        for discussion in &discussions {
            let first = &discussion["notes"][0];
            let place = &first["position"];
            let settled = first["resolvable"] != true || first["resolved"] == true;
            if !place.is_object() && settled {
                comments.extend(items(&discussion["notes"]).filter_map(|note| {
                    match note["system"] == true {
                        true => system(note),
                        false => Some(comment(note)),
                    }
                }));
                continue;
            }
            let current = !place.is_object() || place["head_sha"] == commits["head_sha"];
            let line = |key: &str| place[key].as_u64();
            let spot = match line("new_line") {
                Some(line) => Some(Spot { old: false, line }),
                None => line("old_line").map(|line| Spot { old: true, line }),
            };
            threads.push(Thread {
                node: text(&discussion["id"]),
                id: text(&discussion["id"]),
                path: match place["new_path"].as_str() {
                    Some(path) => path.to_owned(),
                    None => text(&place["old_path"]),
                },
                spot: spot.filter(|_| current),
                outdated: !current,
                resolved: first["resolved"] == true,
                replies: true,
                resolves: first["resolvable"] == true,
                comments: items(&discussion["notes"])
                    .filter(|note| note["system"] != true)
                    .map(comment)
                    .collect(),
            });
        }
        comments.sort_by(|a, b| a.at.cmp(&b.at));
        let summary = summary(&v, &self.branch);
        let mine = summary.author == self.user;
        let open = matches!(summary.state, State::Open | State::Draft);
        let pipeline = &v["head_pipeline"];
        let (checks, more) = self.jobs(pipeline);
        let merge = merge(&v, &self.squash);
        let actions = [
            (open && writes && pipeline.is_null(), Action::Start),
            (
                open && writes && merge.status == "merge.behind",
                Action::Update,
            ),
            (
                open && writes && merge.status == "merge.scheduled",
                Action::Unschedule,
            ),
            (writes && summary.state == State::Draft, Action::Ready),
            (writes && summary.state == State::Open, Action::Draft),
            (writes && open, Action::Close),
            (writes && summary.state == State::Closed, Action::Reopen),
            (
                writes && summary.checks == Some(Checks::Failed),
                Action::Rerun,
            ),
        ];
        Ok(Pull {
            merge,
            checks,
            waiting: Vec::new(),
            actions: (actions.into_iter())
                .filter(|(can, _)| *can)
                .map(|(_, action)| action)
                .collect(),
            approves: approves && !mine,
            requests: writes && !mine,
            summary,
            id: String::new(),
            url: text(&v["web_url"]),
            body: text(&v["description"]),
            base: text(&commits["base_sha"]),
            start: text(&commits["start_sha"]),
            head: text(&commits["head_sha"]),
            comments,
            threads,
            partial: partial || more,
        })
    }

    /// The jobs of `pipeline` and whether some were left out.
    fn jobs(&self, pipeline: &Value) -> (Vec<Check>, bool) {
        let Some(id) = pipeline["id"].as_u64() else {
            return (Vec::new(), false);
        };
        let project = format!("projects/{}", pipeline["project_id"]);
        let mut jobs: Vec<Check> = Vec::new();
        let mut more = false;
        for page in 1..=MAX_PAGES {
            let found = self
                .get(&format!(
                    "{project}/pipelines/{id}/jobs?per_page={JOBS}&page={page}"
                ))
                .unwrap_or_default();
            jobs.extend(items(&found).map(|job| check(job, &project)));
            more = items(&found).count() == JOBS;
            if !more {
                break;
            }
        }
        let whole = check(pipeline, &project);
        let shown = jobs.iter().any(|job| job.state == whole.state);
        let matters = matches!(whole.state, Checks::Failed | Checks::Running);
        if jobs.is_empty() || matters && !shown {
            jobs.push(Check {
                name: "Pipeline".to_owned(),
                job: None,
                ..whole
            });
        }
        (jobs, more)
    }

    pub fn act(&self, pull: &Pull, action: &Action) -> Result<(), String> {
        let state = |event: &str| {
            let change = json!({"state_event":event});
            self.send("PUT", &self.of(pull, ""), change)
        };
        let draft = |draft: bool| self.mutate(pull, "mergeRequestSetDraft", json!({"draft":draft}));
        match action {
            Action::Merge { method, later } => {
                let squash = *method == Method::Squash;
                // The merge itself can only turn squashing on.
                if !squash {
                    self.send("PUT", &self.of(pull, ""), json!({"squash":false}))?;
                }
                self.send(
                    "PUT",
                    &self.of(pull, "/merge"),
                    json!({"sha":pull.head,"squash":squash,"auto_merge":later,
                        "merge_when_pipeline_succeeds":later}),
                )
            }
            Action::Unschedule => self.post(pull, "cancel_merge_when_pipeline_succeeds", json!({})),
            Action::Close => state("close"),
            Action::Reopen => state("reopen"),
            Action::Draft => draft(true),
            Action::Ready => draft(false),
            Action::Update => self.send("PUT", &self.of(pull, "/rebase"), json!({})),
            Action::Rerun => {
                let v = self.get(&self.of(pull, ""))?;
                let pipeline = &v["head_pipeline"];
                let path = format!(
                    "projects/{}/pipelines/{}/retry",
                    pipeline["project_id"], pipeline["id"]
                );
                self.send("POST", &path, json!({}))
            }
            Action::Start => self.post(pull, "pipelines", json!({})),
            Action::Play(job) => self.send("POST", job, json!({})),
            Action::Resolve { thread, resolved } => self.send(
                "PUT",
                &self.of(pull, &format!("/discussions/{thread}")),
                json!({"resolved":resolved}),
            ),
            Action::Allow | Action::Drop => Ok(()),
        }
    }

    /// The discussions and whether some were left out.
    fn discussions(&self, number: u64) -> Result<(Vec<Value>, bool), String> {
        let mut all = Vec::new();
        for page in 1..=MAX_PAGES {
            let found = self.get(&self.at(&format!(
                "merge_requests/{number}/discussions?per_page={DISCUSSIONS}&page={page}"
            )))?;
            let Value::Array(found) = found else { break };
            let last = found.len() < DISCUSSIONS;
            all.extend(found);
            if last {
                return Ok((all, false));
            }
        }
        Ok((all, true))
    }

    pub fn files(&self, number: u64) -> Result<(Vec<File>, bool), String> {
        let mut files = Vec::new();
        for page in 1.. {
            let found = self.get(&self.at(&format!(
                "merge_requests/{number}/diffs?per_page={FILES}&page={page}"
            )))?;
            files.extend(items(&found).map(|f| {
                let diff = f["diff"].as_str().unwrap_or_default();
                let (added, removed) = patch::counts(diff);
                let end = diff.char_indices().nth(MAX_PATCH).map(|(end, _)| end);
                File {
                    path: text(&f["new_path"]),
                    old_path: text(&f["old_path"]),
                    status: match f {
                        f if f["new_file"] == true => 'A',
                        f if f["deleted_file"] == true => 'D',
                        f if f["renamed_file"] == true => 'R',
                        _ => 'M',
                    },
                    added,
                    removed,
                    patch: diff
                        .starts_with("@@")
                        .then(|| diff[..end.unwrap_or(diff.len())].to_owned()),
                    cut: end.is_some(),
                    viewed: false,
                }
            }));
            if items(&found).count() < FILES {
                return Ok((files, false));
            }
            if files.len() >= MAX_FILES {
                break;
            }
        }
        Ok((files, true))
    }

    pub fn content(&self, path: &str, commit: &str) -> Result<String, String> {
        let path = format!("repository/files/{}/raw?ref={commit}", encode(path));
        self.api(&self.at(&path), None)?.check(&self.host)
    }

    pub fn comment(&self, pull: &Pull, body: &str) -> Result<(), String> {
        self.post(pull, "notes", json!({"body":body}))
    }

    pub fn review(&self, pull: &Pull, verdict: Verdict, body: &str) -> Result<(), String> {
        match verdict {
            Verdict::Approved => self.post(pull, "approve", json!({"sha":pull.head}))?,
            Verdict::Changes => self.mutate(pull, "mergeRequestRequestChanges", json!({}))?,
        }
        match body.is_empty() {
            true => Ok(()),
            false => self.comment(pull, body),
        }
    }

    pub fn comment_on(&self, pull: &Pull, place: &Place, body: &str) -> Result<(), String> {
        let mut position = json!({"position_type":"text","base_sha":pull.base,"start_sha":pull.start,
            "head_sha":pull.head,"old_path":place.file.old_path,"new_path":place.file.path});
        for (key, line) in [("old_line", place.old), ("new_line", place.new)] {
            if let Some(line) = line {
                position[key] = line.into();
            }
        }
        self.post(
            pull,
            "discussions",
            json!({"body":body,"position":position}),
        )
    }

    pub fn reply(&self, pull: &Pull, thread: &str, body: &str) -> Result<(), String> {
        let path = format!("discussions/{thread}/notes");
        self.post(pull, &path, json!({"body":body}))
    }
}
