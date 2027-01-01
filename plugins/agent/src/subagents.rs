//! The child sessions in which subagents of the agent work.

use std::sync::mpsc::Sender;

use serde_json::{Value, json};

use crate::acp::{Compaction, SubagentReport};
use crate::page;
use crate::state::{Ctx, Dirty, Item, State, answer_cancelled};

/// The session that something belongs to: a subagent by its index, or `None` for the chat.
pub type Owner = Option<usize>;

pub struct Subagent {
    /// The id of the child session. It is empty once the connection that knows it is gone.
    session: String,
    /// The session that started this one.
    pub parent: Owner,
    pub title: Option<String>,
    pub description: Option<String>,
    cwd: Option<String>,
    /// Whether the agent lets the user stop this subagent alone.
    cancel: bool,
    /// The state of the work, named like the status of a tool call, or `unknown`.
    pub status: &'static str,
    /// Why the work failed.
    pub error: Option<String>,
    /// What the subagent received, said and did.
    pub items: Vec<Item>,
    /// The turn of the chat in which the work last started.
    turn: u64,
}

impl Subagent {
    /// Whether the subagent works or waits for the user.
    pub fn active(&self) -> bool {
        matches!(self.status, "in_progress" | "pending")
    }

    pub fn can_stop(&self) -> bool {
        self.cancel && self.active()
    }
}

impl State {
    /// The owner of what the session `id` sends. `None` when the session is not known.
    pub fn owner_of(&self, id: &Value) -> Option<Owner> {
        let id = id.as_str().filter(|id| !id.is_empty())?;
        if self.session.as_deref() == Some(id) {
            return Some(None);
        }
        let at = self.subagents.iter().position(|sub| sub.session == id)?;
        Some(Some(at))
    }

    pub fn items_of(&mut self, owner: Owner) -> &mut Vec<Item> {
        match owner {
            Some(at) => &mut self.subagents[at].items,
            None => &mut self.items,
        }
    }

    /// The entries of the session that is shown.
    pub fn shown_items(&self) -> &[Item] {
        match self.viewing {
            Some(at) => &self.subagents[at].items,
            None => &self.items,
        }
    }

    /// The entries of all sessions.
    pub fn all_items(&mut self) -> impl Iterator<Item = &mut Item> {
        let children = self.subagents.iter_mut().flat_map(|sub| &mut sub.items);
        self.items.iter_mut().chain(children)
    }

    /// Whether the session that is shown is at work.
    pub fn shown_active(&self) -> bool {
        match self.viewing {
            Some(at) => self.subagents[at].active(),
            None => self.prompting,
        }
    }

    pub fn subagents_active(&self) -> bool {
        self.subagents.iter().any(Subagent::active)
    }

    /// Whether a subagent works that started in the running turn.
    pub fn turn_subagents_active(&self) -> bool {
        self.subagents
            .iter()
            .any(|sub| sub.active() && sub.turn == self.turn)
    }

    /// The folder that a subagent or the nearest one above it works in, when it has its own.
    pub fn directory_of(&self, mut owner: Owner) -> Option<String> {
        while let Some(at) = owner {
            let sub = &self.subagents[at];
            if sub.cwd.is_some() {
                return sub.cwd.clone();
            }
            owner = sub.parent;
        }
        None
    }

    /// The subagent whose row in the session that is shown stands for what `owner` does.
    pub fn row_of(&self, mut owner: Owner) -> Option<usize> {
        while let Some(at) = owner {
            let parent = self.subagents[at].parent;
            if parent == self.viewing {
                return Some(at);
            }
            owner = parent;
        }
        None
    }

    /// The part of the page that a change of `part` in the session of `owner` shows on.
    pub fn shown_part(&self, owner: Owner, part: Dirty) -> Option<Dirty> {
        if owner == self.viewing {
            Some(part)
        } else {
            owner.map(Dirty::Subagent)
        }
    }

    /// Applies a report of the session `parent` about one of its subagents, adding a new one to
    /// its entries. What a replayed session says about work in progress is out of date. The
    /// waiting requests of work that has ended are returned to be answered.
    pub fn report_subagent(
        &mut self,
        parent: Owner,
        report: SubagentReport,
    ) -> (Vec<Dirty>, Vec<Sender<Option<String>>>) {
        let known = self.owner_of(&json!(report.session));
        let at = match known {
            Some(Some(at)) if self.subagents[at].parent == parent => at,
            Some(_) => return (Vec::new(), Vec::new()),
            None => {
                self.subagents.push(Subagent {
                    session: report.session,
                    parent,
                    title: None,
                    description: None,
                    cwd: None,
                    cancel: false,
                    status: "unknown",
                    error: None,
                    items: Vec::new(),
                    turn: self.turn,
                });
                let at = self.subagents.len() - 1;
                self.items_of(parent).push(Item::Subagent(at));
                at
            }
        };
        let (replaying, turn) = (self.replaying, self.turn);
        let sub = &mut self.subagents[at];
        if let Some(title) = report.title {
            sub.title = title;
        }
        if let Some(description) = report.description {
            sub.description = description;
        }
        if let Some(cwd) = report.cwd {
            sub.cwd = cwd;
        }
        if let Some(cancel) = report.cancel {
            sub.cancel = cancel && !replaying;
        }
        if let Some((status, error)) = report.work {
            let was_active = sub.active();
            sub.status = status;
            sub.error = error;
            if replaying && sub.active() {
                sub.status = "unknown";
            }
            if !was_active {
                sub.turn = turn;
            }
        }
        let ended = matches!(sub.status, "failed" | "cancelled");
        let waiting = if ended {
            self.take_waiting(Some(at))
        } else {
            Vec::new()
        };
        let mut dirty = vec![Dirty::Status, Dirty::Subagent(at)];
        if known.is_none() {
            dirty.extend(self.shown_part(parent, Dirty::Chat));
        }
        if ended {
            dirty.push(Dirty::Chat);
        }
        (dirty, waiting)
    }

    /// Adds a message that a subagent received from another session, or changes the text of a
    /// known one. With `more` the text is added to its end. The value tells whether an entry was
    /// added.
    pub fn report_message(&mut self, at: usize, id: String, text: &str, more: bool) -> bool {
        let known = self.subagents[at]
            .items
            .iter_mut()
            .find_map(|item| match item {
                Item::Task { message, text, .. } if *message == id => Some(text),
                _ => None,
            });
        if let Some(shown) = known {
            if !more {
                shown.clear();
            }
            shown.push_str(text);
            return false;
        }
        self.next_id += 1;
        let entry = Item::Task {
            id: self.next_id,
            message: id,
            text: text.to_owned(),
            open: false,
        };
        self.subagents[at].items.push(entry);
        true
    }

    /// Marks the state of all subagents as unknown, as after the end of the connection. All
    /// questions of the agent are cancelled. The waiting requests are returned to be answered.
    pub fn lose_subagents(&mut self) -> Vec<Sender<Option<String>>> {
        self.questions.clear();
        let mut waiting = Vec::new();
        for at in 0..self.subagents.len() {
            waiting.extend(self.take_waiting(Some(at)));
            let sub = &mut self.subagents[at];
            sub.session.clear();
            sub.cancel = false;
            if sub.active() {
                sub.status = "unknown";
            }
        }
        waiting
    }

    /// Applies a compaction that the agent reported, in the session of `owner`. Chunks append to
    /// the summary that the compaction holds, a `summary` field replaces it. Whether the entries
    /// of the timeline changed is returned.
    pub fn report_compaction(&mut self, owner: Owner, compaction: Compaction) -> bool {
        let Compaction {
            id,
            status,
            error,
            summary,
            replace,
        } = compaction;
        let items = self.items_of(owner);
        let at = items.iter().position(|item| match item {
            Item::Compaction { id: known, .. } => known == &id,
            _ => false,
        });
        let (at, created) = match at {
            Some(at) => (at, false),
            None => {
                items.push(Item::Compaction {
                    id: id.clone(),
                    status: "in_progress".to_owned(),
                    error: None,
                    summary: String::new(),
                });
                (items.len() - 1, true)
            }
        };
        let Item::Compaction {
            status: shown_status,
            error: shown_error,
            summary: shown_summary,
            ..
        } = &mut items[at]
        else {
            return false;
        };
        let mut changed = false;
        if !status.is_empty() && *shown_status != status {
            *shown_status = status;
            changed = true;
        }
        if let Some(error) = error
            && *shown_error != error
        {
            *shown_error = error;
            changed = true;
        }
        match summary {
            Some(summary) if replace => {
                if *shown_summary != summary {
                    *shown_summary = summary;
                    changed = true;
                }
            }
            Some(summary) if !summary.is_empty() => {
                shown_summary.push_str(&summary);
                changed = true;
            }
            Some(_) => {}
            None => {}
        }
        changed || created
    }
}

/// Shows what the subagent `at` does in place of the chat.
pub fn open(ctx: &Ctx, at: usize) {
    {
        let mut state = ctx.lock();
        if at >= state.subagents.len() {
            return;
        }
        state.viewing = Some(at);
        state.shown_end = None;
    }
    page::render(ctx);
}

/// Shows the session that started the subagent that is shown.
pub fn back(ctx: &Ctx) {
    let chat = {
        let mut state = ctx.lock();
        let Some(at) = state.viewing else {
            return;
        };
        state.viewing = state.subagents[at].parent;
        state.shown_end = None;
        state.viewing.is_none()
    };
    page::render(ctx);
    if chat {
        page::focus_input(ctx);
    }
}

/// Stops the subagent that is shown. Its agent and the other subagents go on.
pub fn stop(ctx: &Ctx) {
    let (conn, session, waiting) = {
        let mut state = ctx.lock();
        let Some(at) = state.viewing.filter(|at| state.subagents[*at].can_stop()) else {
            return;
        };
        (
            state.connection.clone(),
            state.subagents[at].session.clone(),
            state.take_waiting(Some(at)),
        )
    };
    answer_cancelled(waiting);
    page::touch(ctx, &[Dirty::Chat, Dirty::Status]);
    if let Some(conn) = conn {
        conn.notify("session/cancel", json!({"sessionId": session}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::Compaction;

    fn compaction(status: &str, summary: Option<&str>, replace: bool) -> Compaction {
        Compaction {
            id: "c1".to_owned(),
            status: status.to_owned(),
            error: None,
            summary: summary.map(str::to_owned),
            replace,
        }
    }

    #[test]
    fn report_compaction_tracks_status_and_summary() {
        let mut state = State::new();
        assert!(state.report_compaction(None, compaction("in_progress", None, true)));
        assert!(!state.report_compaction(None, compaction("in_progress", None, true)));
        assert!(state.report_compaction(None, compaction("", Some("part 1"), false)));
        assert!(state.report_compaction(None, compaction("", Some(" part 2"), false)));
        assert!(!state.report_compaction(None, compaction("", Some(""), false)));
        assert!(state.report_compaction(None, compaction("completed", Some("whole"), true)));

        let Item::Compaction {
            status,
            error,
            summary,
            ..
        } = &state.items[0]
        else {
            panic!("expected compaction item");
        };
        assert_eq!(status, "completed");
        assert!(error.is_none());
        assert_eq!(summary, "whole");

        assert!(state.report_compaction(
            None,
            Compaction {
                id: "c1".into(),
                status: "failed".into(),
                error: Some(Some("boom".into())),
                summary: None,
                replace: true,
            }
        ));
        let Item::Compaction { status, error, .. } = &state.items[0] else {
            panic!("expected compaction item");
        };
        assert_eq!(status, "failed");
        assert_eq!(error.as_deref(), Some("boom"));

        assert!(state.report_compaction(
            None,
            Compaction {
                id: "c1".into(),
                status: "failed".into(),
                error: Some(None),
                summary: None,
                replace: true,
            }
        ));
        let Item::Compaction { error, .. } = &state.items[0] else {
            panic!("expected compaction item");
        };
        assert!(error.is_none());
    }
}
