//! GitHub through `gh api`.

use crate::forge::{
    Action, Check, Checks, Comment, File, Filter, Issue, List, MAX_FILES, MAX_PATCH, Merge, Method,
    Output, Place, Pull, Repo, Spot, State, Summary, Thread, Verdict, encode, items, run, text,
};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::thread;
use std::time::Duration;
use winc_plugin::Host;

const SUMMARY: &str = "number title state isDraft updatedAt headRefName baseRefName reviewDecision
    totalCommentsCount author{login} statusCheckRollup{state}
    labels(first:10){nodes{name}} baseRepository{defaultBranchRef{name}}";
const ISSUE: &str = "number title state stateReason updatedAt author{login}
    notes:comments{totalCount} labels(first:10){nodes{name}}";
const DETAILS: &str = "id url body viewerDidAuthor baseRefOid headRefOid isCrossRepository
    mergeable mergeStateStatus isMergeQueueEnabled isInMergeQueue autoMergeRequest{mergeMethod} viewerCanMergeAsAdmin
    viewerCanEnableAutoMerge viewerCanDisableAutoMerge viewerCanClose viewerCanReopen
    viewerCanUpdate viewerCanUpdateBranch
    comments(last:100){totalCount nodes{author{login} body createdAt isMinimized}}
    reviews(last:100){totalCount nodes{author{login} body state submittedAt isMinimized}}
    reviewThreads(last:100){totalCount nodes{id path line diffSide subjectType isResolved
      isOutdated viewerCanReply viewerCanResolve viewerCanUnresolve
      comments(first:50){totalCount nodes{databaseId author{login} body createdAt isMinimized}}}}
";
const CHECKS: &str = "statusCheckRollup{contexts(first:100,after:$after){
    pageInfo{hasNextPage endCursor} nodes{
      ... on CheckRun{name status conclusion detailsUrl startedAt completedAt
        isRequired(pullRequestNumber:$number)
        checkSuite{workflowRun{databaseId event workflow{name}}}}
      ... on StatusContext{context state targetUrl isRequired(pullRequestNumber:$number)}}}}";
/// How long GitHub needs to find out whether a pull request can be merged. The first question
/// starts that.
const MERGEABLE: Duration = Duration::from_secs(2);
/// Pages of checks read of a pull request.
const MAX_PAGES: usize = 10;
/// Files of a request, small enough for the output limit with the longest patches.
const FILES: usize = 50;

pub struct Client {
    host: Host,
    repo: Repo,
}

fn summary(v: &Value) -> Summary {
    Summary {
        sign: '#',
        number: v["number"].as_u64().unwrap_or_default(),
        title: text(&v["title"]),
        author: author(v),
        state: match v["state"].as_str() {
            Some("MERGED") => State::Merged,
            Some("CLOSED") => State::Closed,
            _ if v["isDraft"] == true => State::Draft,
            _ => State::Open,
        },
        updated: text(&v["updatedAt"]),
        from: text(&v["headRefName"]),
        to: text(&v["baseRefName"]),
        usual: v["baseRefName"] == v["baseRepository"]["defaultBranchRef"]["name"],
        comments: v["totalCommentsCount"].as_u64().unwrap_or_default(),
        verdict: verdict(&v["reviewDecision"]),
        checks: v["statusCheckRollup"]["state"].as_str().map(checks),
        labels: names(&v["labels"], "name"),
    }
}

/// The field `key` of the nodes in `list`.
fn names(list: &Value, key: &str) -> Vec<String> {
    items(&list["nodes"]).map(|v| text(&v[key])).collect()
}

fn topic(v: &Value) -> Summary {
    Summary {
        state: match (v["state"].as_str(), v["stateReason"].as_str()) {
            (Some("CLOSED"), Some("NOT_PLANNED" | "DUPLICATE")) => State::Dropped,
            (Some("CLOSED"), _) => State::Done,
            _ => State::Open,
        },
        usual: true,
        comments: v["notes"]["totalCount"].as_u64().unwrap_or_default(),
        ..summary(v)
    }
}

/// Whether `list` has more nodes than were read.
fn left_out(list: &Value) -> bool {
    list["totalCount"].as_u64() > list["nodes"].as_array().map(|nodes| nodes.len() as u64)
}

/// Reads the state of a check, a status or all of them.
fn checks(state: &str) -> Checks {
    match state {
        "SUCCESS" => Checks::Passed,
        "FAILURE" | "ERROR" | "CANCELLED" | "TIMED_OUT" | "STARTUP_FAILURE" | "ACTION_REQUIRED" => {
            Checks::Failed
        }
        "NEUTRAL" | "SKIPPED" | "STALE" => Checks::Skipped,
        _ => Checks::Running,
    }
}

fn check(v: &Value) -> Check {
    if v["context"].is_string() {
        let state = text(&v["state"]);
        return Check {
            name: text(&v["context"]),
            state: checks(&state),
            label: state,
            url: text(&v["targetUrl"]),
            required: v["isRequired"] == true,
            seconds: None,
            run: None,
            job: None,
        };
    }
    let run = &v["checkSuite"]["workflowRun"];
    let state = [&v["conclusion"], &v["status"]]
        .into_iter()
        .find(|state| state.is_string())
        .map(text)
        .unwrap_or_default();
    let at = |key: &str| v[key].as_str()?.parse::<Timestamp>().ok();
    Check {
        name: match run["workflow"]["name"].as_str() {
            Some(workflow) => format!("{workflow} / {}", text(&v["name"])),
            None => text(&v["name"]),
        },
        state: checks(&state),
        label: state,
        url: text(&v["detailsUrl"]),
        required: v["isRequired"] == true,
        seconds: at("startedAt")
            .zip(at("completedAt"))
            .map(|(start, end)| end.as_second() - start.as_second()),
        run: run["databaseId"].as_u64().map(|id| id.to_string()),
        job: None,
    }
}

/// The checks in `contexts` without those that a later run repeated.
fn latest(contexts: &[Value]) -> Vec<Check> {
    let key = |v: &Value| {
        let run = &v["checkSuite"]["workflowRun"];
        [
            &v["name"],
            &v["context"],
            &run["workflow"]["name"],
            &run["event"],
        ]
        .map(text)
    };
    let mut newest: HashMap<[String; 4], &Value> = HashMap::new();
    for v in contexts {
        let known = newest.entry(key(v)).or_insert(v);
        if text(&v["startedAt"]) > text(&known["startedAt"]) {
            *known = v;
        }
    }
    (contexts.iter())
        .filter(|v| newest[&key(v)] == *v)
        .map(check)
        .collect()
}

/// Reads whether the pull request `v` of `repository` can be merged.
fn merge(repository: &Value, v: &Value, writes: bool) -> Merge {
    let open = v["state"] == "OPEN" && v["isDraft"] != true;
    let state = v["mergeStateStatus"].as_str().unwrap_or_default();
    let conflicts = v["mergeable"] == "CONFLICTING";
    let queue = v["isMergeQueueEnabled"] == true;
    let queued = v["isInMergeQueue"] == true;
    let status = match state {
        _ if v["isDraft"] == true => "merge.draft",
        _ if conflicts => "merge.conflicts",
        _ if queued || v["autoMergeRequest"].is_object() => "merge.scheduled",
        "CLEAN" | "HAS_HOOKS" => "merge.ready",
        "UNSTABLE" => "merge.unstable",
        "BEHIND" => "merge.behind",
        "BLOCKED" => "merge.blocked",
        _ => "merge.checking",
    };
    let usual = repository["viewerDefaultMergeMethod"].as_str();
    let mut methods: Vec<Method> = [
        ("mergeCommitAllowed", Method::Merge),
        ("squashMergeAllowed", Method::Squash),
        ("rebaseMergeAllowed", Method::Rebase),
    ]
    .into_iter()
    .filter(|(key, _)| repository[*key] == true)
    .map(|(_, method)| method)
    .collect();
    methods.sort_by_key(|method| Some(name(*method)) != usual);
    let free = !queue && matches!(state, "CLEAN" | "HAS_HOOKS" | "UNSTABLE");
    let queues = queue && writes && !conflicts;
    Merge {
        status,
        ready: status == "merge.ready",
        now: open
            && writes
            && !conflicts
            && !queued
            && (free || v["viewerCanMergeAsAdmin"] == true),
        later: open && !queued && (v["viewerCanEnableAutoMerge"] == true || queues),
        methods,
    }
}

/// What GitHub calls `method`.
fn name(method: Method) -> &'static str {
    match method {
        Method::Merge => "MERGE",
        Method::Squash => "SQUASH",
        Method::Rebase => "REBASE",
    }
}

fn verdict(state: &Value) -> Option<Verdict> {
    match state.as_str()? {
        "APPROVED" => Some(Verdict::Approved),
        "CHANGES_REQUESTED" => Some(Verdict::Changes),
        _ => None,
    }
}

/// The author of `v`. GitHub has none when the account was deleted.
fn author(v: &Value) -> String {
    v["author"]["login"].as_str().unwrap_or("ghost").to_owned()
}

/// The comments of `list` that nobody has hidden.
fn shown(list: &Value) -> impl Iterator<Item = &Value> {
    items(&list["nodes"]).filter(|c| c["isMinimized"] != true)
}

fn comment(v: &Value, at: &str) -> Comment {
    Comment {
        author: author(v),
        at: text(&v[at]),
        body: text(&v["body"]),
        verdict: verdict(&v["state"]),
    }
}

impl Client {
    pub fn new(host: &Host, repo: Repo) -> Self {
        Self {
            host: host.clone(),
            repo,
        }
    }

    /// Asks for `path`, or sends the body of `change` to it with the method it names.
    fn api(
        &self,
        options: &[&str],
        path: &str,
        change: Option<(&str, Value)>,
    ) -> Result<Output, String> {
        let hostname = format!("--hostname={}", self.repo.host);
        let mut argv = vec!["gh", "api", &hostname];
        argv.extend(options);
        let method = change.as_ref().map(|(name, _)| format!("--method={name}"));
        if let Some(method) = &method {
            argv.extend([method, "--input=-"]);
        }
        argv.push(path);
        let stdin = change.map(|(_, body)| body.to_string()).unwrap_or_default();
        run(&self.host, &argv, &stdin)
    }

    /// The address of `path` in the repository.
    fn at(&self, path: &str) -> String {
        format!("repos/{}/{path}", self.repo.path)
    }

    fn send(&self, method: &str, path: &str, body: Value) -> Result<(), String> {
        self.api(&[], &self.at(path), Some((method, body)))?
            .check(&self.host)
            .map(drop)
    }

    fn post(&self, path: &str, body: Value) -> Result<(), String> {
        self.send("POST", path, body)
    }

    /// Runs the mutation `name` with `input`.
    fn mutate(&self, name: &str, input: Value) -> Result<(), String> {
        let mut kind = name.to_owned();
        kind[..1].make_ascii_uppercase();
        let query =
            format!("mutation($input:{kind}Input!){{{name}(input:$input){{clientMutationId}}}}");
        let body = json!({"query":query,"variables":{"input":input}});
        let output = self.api(&[], "graphql", Some(("POST", body)))?;
        output.check(&self.host).map(drop)
    }

    fn graphql(&self, query: &str, variables: Value) -> Result<Value, String> {
        let body = json!({"query":query,"variables":variables});
        let output = self.api(&[], "graphql", Some(("POST", body)))?;
        let mut reply: Value = serde_json::from_str(&output.stdout).unwrap_or_default();
        let answered = |v: &Value| {
            v.as_object()
                .is_some_and(|data| data.values().all(|v| !v.is_null()))
        };
        match answered(&reply["data"]) {
            true => Ok(reply["data"].take()),
            false => output.json(&self.host),
        }
    }

    fn about(&self, number: u64) -> Value {
        let (owner, name) = self.repo.path.split_once('/').unwrap_or_default();
        json!({"owner":owner,"name":name,"number":number})
    }

    pub fn list(&self, filter: Filter, search: &str, after: Option<&str>) -> Result<List, String> {
        let filter = match filter {
            Filter::Open | Filter::Assigned => "is:open",
            Filter::Review => "is:open review-requested:@me",
            Filter::Mine => "is:open author:@me",
            Filter::Merged => "is:merged",
            Filter::Closed => "is:closed is:unmerged",
        };
        let filter = format!("is:pr {filter} {search}");
        self.search(
            &filter,
            &format!("PullRequest{{{SUMMARY}}}"),
            after,
            summary,
        )
    }

    pub fn issues(
        &self,
        filter: Filter,
        search: &str,
        after: Option<&str>,
    ) -> Result<List, String> {
        let filter = match filter {
            Filter::Assigned => "is:open assignee:@me",
            Filter::Mine => "is:open author:@me",
            Filter::Closed | Filter::Merged => "is:closed",
            Filter::Open | Filter::Review => "is:open",
        };
        let filter = format!("is:issue {filter} {search}");
        self.search(&filter, &format!("Issue{{{ISSUE}}}"), after, topic)
    }

    /// Reads what `filter` finds with the fields that `kind` names.
    fn search(
        &self,
        filter: &str,
        kind: &str,
        after: Option<&str>,
        read: fn(&Value) -> Summary,
    ) -> Result<List, String> {
        let query = format!(
            "query($owner:String!,$name:String!,$q:String!,$after:String){{
              repository(owner:$owner,name:$name){{nameWithOwner}}
              search(type:ISSUE,query:$q,first:30,after:$after){{
                pageInfo{{hasNextPage endCursor}} nodes{{... on {kind}}}}}}}"
        );
        let scope = format!("repo:{} sort:updated-desc {filter}", self.repo.path);
        let mut variables = self.about(0);
        variables["q"] = scope.into();
        variables["after"] = after.into();
        let found = self.graphql(&query, variables)?;
        let path = text(&found["repository"]["nameWithOwner"]);
        if !path.eq_ignore_ascii_case(&self.repo.path) {
            let host = self.repo.host.clone();
            return Self::new(&self.host, Repo { host, path }).search(filter, kind, after, read);
        }
        let found = &found["search"];
        let more = found["pageInfo"]["hasNextPage"] == true;
        Ok(List {
            entries: items(&found["nodes"]).map(read).collect(),
            next: more.then(|| text(&found["pageInfo"]["endCursor"])),
        })
    }

    pub fn issue(&self, number: u64) -> Result<Option<Issue>, String> {
        let query = format!(
            "query($owner:String!,$name:String!,$number:Int!){{
              repository(owner:$owner,name:$name){{issueOrPullRequest(number:$number){{__typename
                ... on Issue{{{ISSUE} url body viewerCanClose viewerCanReopen milestone{{title}}
                assignees(first:10){{nodes{{login}}}}
                comments(last:100){{totalCount nodes{{author{{login}} body createdAt isMinimized}}}}}}}}}}}}"
        );
        let reply = self.graphql(&query, self.about(number))?;
        let v = &reply["repository"]["issueOrPullRequest"];
        if v.is_null() {
            let number = number.to_string();
            let messages = self.host.messages();
            return Err(messages.format("notfound", &[("number", &number)]));
        }
        if v["__typename"] != "Issue" {
            return Ok(None);
        }
        let open = v["state"] == "OPEN";
        let closes = open && v["viewerCanClose"] == true;
        let actions = [
            (closes, Action::Close),
            (closes, Action::Drop),
            (!open && v["viewerCanReopen"] == true, Action::Reopen),
        ];
        Ok(Some(Issue {
            summary: topic(v),
            url: text(&v["url"]),
            body: text(&v["body"]),
            assignees: names(&v["assignees"], "login"),
            milestone: text(&v["milestone"]["title"]),
            actions: (actions.into_iter())
                .filter(|(can, _)| *can)
                .map(|(_, action)| action)
                .collect(),
            comments: shown(&v["comments"])
                .map(|c| comment(c, "createdAt"))
                .collect(),
            partial: left_out(&v["comments"]),
        }))
    }

    pub fn act_on_issue(&self, number: u64, action: &Action) -> Result<(), String> {
        let change = match action {
            Action::Close => json!({"state":"closed","state_reason":"completed"}),
            Action::Drop => json!({"state":"closed","state_reason":"not_planned"}),
            Action::Reopen => json!({"state":"open"}),
            _ => return Ok(()),
        };
        self.send("PATCH", &format!("issues/{number}"), change)
    }

    pub fn pull(&self, number: u64) -> Result<Pull, String> {
        let query = format!(
            "query($owner:String!,$name:String!,$number:Int!,$after:String){{
              repository(owner:$owner,name:$name){{viewerPermission viewerDefaultMergeMethod
                mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed
                pullRequest(number:$number){{{SUMMARY} {DETAILS} rollup:{CHECKS}}}}}}}"
        );
        let mut reply = self.graphql(&query, self.about(number))?;
        let writes = matches!(
            reply["repository"]["viewerPermission"].as_str(),
            Some("WRITE" | "MAINTAIN" | "ADMIN")
        );
        let v = &reply["repository"]["pullRequest"];
        if writes && v["state"] == "OPEN" && v["mergeable"] == "UNKNOWN" {
            thread::sleep(MERGEABLE);
            reply = self.graphql(&query, self.about(number))?;
        }
        let repository = &mut reply["repository"];
        let v = repository["pullRequest"].take();
        if v.is_null() {
            return Err(self.host.tr("failed").to_owned());
        }
        let mut comments: Vec<Comment> = shown(&v["comments"])
            .map(|c| comment(c, "createdAt"))
            .collect();
        comments.extend(
            (items(&v["reviews"]["nodes"]))
                .filter(|r| r["state"] != "PENDING")
                .map(|r| match r["isMinimized"] == true {
                    true => Comment {
                        body: String::new(),
                        ..comment(r, "submittedAt")
                    },
                    false => comment(r, "submittedAt"),
                })
                .filter(|r| r.verdict.is_some() || !r.body.is_empty()),
        );
        comments.sort_by(|a, b| a.at.cmp(&b.at));
        let threads = items(&v["reviewThreads"]["nodes"]).map(|t| Thread {
            node: text(&t["id"]),
            id: t["comments"]["nodes"][0]["databaseId"].to_string(),
            path: text(&t["path"]),
            spot: t["line"]
                .as_u64()
                .filter(|_| t["isOutdated"] != true && t["subjectType"] != "FILE")
                .map(|line| Spot {
                    old: t["diffSide"] == "LEFT",
                    line,
                }),
            outdated: t["isOutdated"] == true,
            resolved: t["isResolved"] == true,
            replies: t["viewerCanReply"] == true,
            resolves: t["viewerCanResolve"] == true || t["viewerCanUnresolve"] == true,
            comments: shown(&t["comments"])
                .map(|c| comment(c, "createdAt"))
                .collect(),
        });
        let (checks, more) = self.checks(number, &v["rollup"]["contexts"])?;
        let summary = summary(&v);
        let open = matches!(summary.state, State::Open | State::Draft);
        let waiting = match open && writes && v["isCrossRepository"] == true {
            true => self.waiting(&text(&v["headRefOid"])),
            false => Vec::new(),
        };
        let can = |key: &str| v[key] == true;
        let failed = |c: &Check| c.state == Checks::Failed && c.run.is_some();
        let actions = [
            (!waiting.is_empty(), Action::Allow),
            (
                can("viewerCanUpdateBranch") && open && v["mergeable"] != "CONFLICTING",
                Action::Update,
            ),
            (can("viewerCanDisableAutoMerge"), Action::Unschedule),
            (
                can("viewerCanUpdate") && summary.state == State::Draft,
                Action::Ready,
            ),
            (
                can("viewerCanUpdate") && summary.state == State::Open,
                Action::Draft,
            ),
            (can("viewerCanClose") && open, Action::Close),
            (
                can("viewerCanReopen") && summary.state == State::Closed,
                Action::Reopen,
            ),
            (writes && checks.iter().any(failed), Action::Rerun),
        ];
        Ok(Pull {
            merge: merge(repository, &v, writes),
            checks,
            waiting,
            actions: (actions.into_iter())
                .filter(|(can, _)| *can)
                .map(|(_, action)| action)
                .collect(),
            summary,
            id: text(&v["id"]),
            url: text(&v["url"]),
            body: text(&v["body"]),
            approves: v["viewerDidAuthor"] != true,
            requests: v["viewerDidAuthor"] != true,
            base: String::new(),
            start: text(&v["baseRefOid"]),
            head: text(&v["headRefOid"]),
            comments,
            threads: threads.collect(),
            partial: ["comments", "reviews", "reviewThreads"]
                .iter()
                .any(|list| left_out(&v[list]))
                || more
                || items(&v["reviewThreads"]["nodes"]).any(|t| left_out(&t["comments"])),
        })
    }

    /// The checks whose first page is `contexts`, and whether some were left out.
    fn checks(&self, number: u64, contexts: &Value) -> Result<(Vec<Check>, bool), String> {
        let query = format!(
            "query($owner:String!,$name:String!,$number:Int!,$after:String){{
              repository(owner:$owner,name:$name){{pullRequest(number:$number){{{CHECKS}}}}}}}"
        );
        let mut variables = self.about(number);
        let mut found = contexts.clone();
        let mut all: Vec<Value> = items(&found["nodes"]).cloned().collect();
        for _ in 1..MAX_PAGES {
            if found["pageInfo"]["hasNextPage"] != true {
                break;
            }
            variables["after"] = found["pageInfo"]["endCursor"].take();
            let mut reply = self.graphql(&query, variables.clone())?;
            found = reply["repository"]["pullRequest"]["statusCheckRollup"]["contexts"].take();
            all.extend(items(&found["nodes"]).cloned());
        }
        Ok((latest(&all), found["pageInfo"]["hasNextPage"] == true))
    }

    /// The runs of `commit` that a maintainer has to allow. Without the right to see them there are
    /// none.
    fn waiting(&self, commit: &str) -> Vec<(String, String)> {
        let path = self.at(&format!(
            "actions/runs?head_sha={commit}&status=action_required&per_page=100"
        ));
        let found = self.api(&["--jq=[.workflow_runs[]|{id,name}]"], &path, None);
        let found = found.and_then(|output| output.json(&self.host));
        items(&found.unwrap_or_default())
            .map(|run| (run["id"].to_string(), text(&run["name"])))
            .collect()
    }

    pub fn act(&self, pull: &Pull, action: &Action) -> Result<(), String> {
        let path = format!("pulls/{}", pull.summary.number);
        let this = || json!({"pullRequestId":pull.id});
        match action {
            Action::Merge {
                method,
                later: true,
            } => self.mutate(
                "enablePullRequestAutoMerge",
                json!({"pullRequestId":pull.id,"mergeMethod":name(*method),
                    "expectedHeadOid":pull.head}),
            ),
            Action::Merge { method, .. } => self.send(
                "PUT",
                &format!("{path}/merge"),
                json!({"sha":pull.head,"merge_method":name(*method).to_lowercase()}),
            ),
            Action::Unschedule => self.mutate("disablePullRequestAutoMerge", this()),
            Action::Close => self.send("PATCH", &path, json!({"state":"closed"})),
            Action::Reopen => self.send("PATCH", &path, json!({"state":"open"})),
            Action::Draft => self.mutate("convertPullRequestToDraft", this()),
            Action::Ready => self.mutate("markPullRequestReadyForReview", this()),
            Action::Update => self.send(
                "PUT",
                &format!("{path}/update-branch"),
                json!({"expected_head_sha":pull.head}),
            ),
            Action::Rerun => {
                let runs: HashSet<&String> = (pull.checks.iter())
                    .filter(|check| check.state == Checks::Failed)
                    .filter_map(|check| check.run.as_ref())
                    .collect();
                runs.into_iter().try_for_each(|run| {
                    self.post(&format!("actions/runs/{run}/rerun-failed-jobs"), json!({}))
                })
            }
            Action::Allow => pull.waiting.iter().try_for_each(|(run, _)| {
                self.post(&format!("actions/runs/{run}/approve"), json!({}))
            }),
            Action::Resolve { thread, resolved } => self.mutate(
                match resolved {
                    true => "resolveReviewThread",
                    false => "unresolveReviewThread",
                },
                json!({"threadId":thread}),
            ),
            Action::Start | Action::Play(_) | Action::Drop => Ok(()),
        }
    }

    pub fn files(&self, number: u64) -> Result<(Vec<File>, bool), String> {
        let (viewed, files) = thread::scope(|scope| {
            let viewed = scope.spawn(|| self.viewed(number));
            let files = self.patches(number);
            (viewed.join(), files)
        });
        let (mut files, more) = files?;
        if let Ok(viewed) = viewed {
            let viewed = viewed?;
            for file in &mut files {
                file.viewed = viewed.contains(&file.path);
            }
        }
        Ok((files, more))
    }

    fn patches(&self, number: u64) -> Result<(Vec<File>, bool), String> {
        let filter = format!(
            "[.[]|{{filename,previous_filename,status,additions,deletions,\
             patch:(.patch|if . then .[:{MAX_PATCH}] else null end),\
             cut:((.patch//\"\"|length)>{MAX_PATCH})}}]"
        );
        let filter = format!("--jq={filter}");
        let mut files = Vec::new();
        for page in 1.. {
            let path = self.at(&format!(
                "pulls/{number}/files?per_page={FILES}&page={page}"
            ));
            let found = self.api(&[&filter], &path, None)?.json(&self.host)?;
            files.extend(items(&found).map(|f| {
                let path = text(&f["filename"]);
                File {
                    old_path: match f["previous_filename"].as_str() {
                        Some(old) => old.to_owned(),
                        None => path.clone(),
                    },
                    path,
                    status: match f["status"].as_str() {
                        Some("added" | "copied") => 'A',
                        Some("removed") => 'D',
                        Some("renamed") => 'R',
                        _ => 'M',
                    },
                    added: f["additions"].as_u64().unwrap_or_default(),
                    removed: f["deletions"].as_u64().unwrap_or_default(),
                    patch: f["patch"].as_str().map(str::to_owned),
                    cut: f["cut"] == true,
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

    /// The files that the user marked as viewed.
    fn viewed(&self, number: u64) -> Result<HashSet<String>, String> {
        let query = "query($owner:String!,$name:String!,$number:Int!,$after:String){
            repository(owner:$owner,name:$name){pullRequest(number:$number){
              files(first:100,after:$after){pageInfo{hasNextPage endCursor}
              nodes{path viewerViewedState}}}}}";
        let mut variables = self.about(number);
        let mut viewed = HashSet::new();
        for _ in 0..MAX_FILES / 100 {
            let reply = self.graphql(query, variables.clone())?;
            let files = &reply["repository"]["pullRequest"]["files"];
            viewed.extend(
                items(&files["nodes"])
                    .filter(|f| f["viewerViewedState"] == "VIEWED")
                    .map(|f| text(&f["path"])),
            );
            if files["pageInfo"]["hasNextPage"] != true {
                break;
            }
            variables["after"] = files["pageInfo"]["endCursor"].clone();
        }
        Ok(viewed)
    }

    pub fn content(&self, path: &str, commit: &str) -> Result<String, String> {
        let path: Vec<String> = path.split('/').map(encode).collect();
        let path = self.at(&format!("contents/{}?ref={commit}", path.join("/")));
        self.api(
            &["--header=Accept: application/vnd.github.raw+json"],
            &path,
            None,
        )?
        .check(&self.host)
    }

    pub fn base(&self, pull: &Pull) -> Result<String, String> {
        let path = self.at(&format!(
            "compare/{}...{}?per_page=1",
            pull.start, pull.head
        ));
        let commit = self.api(&["--jq=.merge_base_commit.sha"], &path, None)?;
        Ok(commit.check(&self.host)?.trim().to_owned())
    }

    /// Comments on a pull request or an issue.
    pub fn comment(&self, number: u64, body: &str) -> Result<(), String> {
        let path = format!("issues/{number}/comments");
        self.post(&path, json!({"body":body}))
    }

    pub fn review(&self, pull: &Pull, verdict: Verdict, body: &str) -> Result<(), String> {
        let event = match verdict {
            Verdict::Approved => "APPROVE",
            Verdict::Changes => "REQUEST_CHANGES",
        };
        self.post(
            &format!("pulls/{}/reviews", pull.summary.number),
            json!({"event":event,"body":body,"commit_id":pull.head}),
        )
    }

    pub fn comment_on(&self, pull: &Pull, place: &Place, body: &str) -> Result<(), String> {
        let (side, line) = match place.new {
            Some(line) => ("RIGHT", Some(line)),
            None => ("LEFT", place.old),
        };
        self.post(
            &format!("pulls/{}/comments", pull.summary.number),
            json!({"body":body,"commit_id":pull.head,"path":place.file.path,"side":side,
                "line":line}),
        )
    }

    pub fn reply(&self, pull: &Pull, thread: &str, body: &str) -> Result<(), String> {
        let path = format!("pulls/{}/comments/{thread}/replies", pull.summary.number);
        self.post(&path, json!({"body":body}))
    }

    pub fn view(&self, pull: &Pull, path: &str, viewed: bool) -> Result<(), String> {
        let name = match viewed {
            true => "markFileAsViewed",
            false => "unmarkFileAsViewed",
        };
        self.mutate(name, json!({"pullRequestId":pull.id,"path":path}))
    }
}
