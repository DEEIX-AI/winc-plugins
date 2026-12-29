//! The permission requests of the agent.

use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use serde_json::{Value, json};

use crate::acp::{self, AcpError, PermissionOption};
use crate::page;
use crate::review;
use crate::state::{Ctx, Dirty, Prompt, answer_cancelled};

/// Picks the safest allow option for client-side bypass, preferring `allow_always` then
/// `allow_once`. Returns `None` when the agent offered no allow option.
pub fn auto_approve_option(options: &[PermissionOption]) -> Option<&PermissionOption> {
    options
        .iter()
        .find(|option| option.kind == "allow_always")
        .or_else(|| options.iter().find(|option| option.kind == "allow_once"))
}

/// Immediately approves any permission prompts currently waiting in `ctx`.
pub fn approve_pending(ctx: &Ctx) {
    let approved: Vec<(std::sync::mpsc::Sender<Option<String>>, String, Dirty)> = {
        let mut state = ctx.lock();
        let viewing = state.viewing;
        let concise = state.concise();
        let mut approved = Vec::new();
        for (at, tool) in state.tools.iter_mut().enumerate() {
            let Some(chosen) = tool
                .prompt
                .as_ref()
                .and_then(|prompt| auto_approve_option(&prompt.options))
                .map(|option| option.id.clone())
            else {
                continue;
            };
            if let Some(prompt) = tool.prompt.take() {
                let part = if tool.owner == viewing && !concise {
                    Dirty::Tool(at)
                } else {
                    Dirty::Chat
                };
                approved.push((prompt.answer, chosen, part));
            }
        }
        approved
    };
    if approved.is_empty() {
        return;
    }
    let mut dirty = vec![Dirty::Status, Dirty::Actions];
    for (answer, option_id, part) in approved {
        let _ = answer.send(Some(option_id));
        if !dirty.contains(&part) {
            dirty.push(part);
        }
    }
    page::touch(ctx, &dirty);
}

/// Removes a permission request that the agent has withdrawn.
pub fn withdraw(ctx: &Ctx, generation: u64, request: &Value) {
    let prompt = {
        let mut state = ctx.lock();
        if state.generation != generation {
            return;
        }
        state
            .tools
            .iter_mut()
            .find_map(|tool| tool.prompt.take_if(|prompt| prompt.request == *request))
    };
    if let Some(prompt) = prompt {
        answer_cancelled(vec![prompt.answer]);
        page::touch(ctx, &[Dirty::Chat, Dirty::Status, Dirty::Actions]);
    }
}

/// A shown permission request: the id of its tool call and where the choice of the user arrives.
pub struct Asked {
    id: String,
    choice: Receiver<Option<String>>,
}

/// `session/request_permission`: the options appear on the tool call, or are auto-approved when
/// client-side bypass is enabled.
pub fn ask(ctx: &Ctx, request: &Value, params: &Value) -> Result<Asked, AcpError> {
    let Some((report, options)) = acp::permission_request(params) else {
        return Err(AcpError::new(
            acp::INVALID_PARAMS,
            "A permission request needs a tool call and options.",
        ));
    };
    let (answer, choice) = channel();
    let (dirty, id, auto) = {
        let mut state = ctx.lock();
        let Some(owner) = state.owner_of(&params["sessionId"]) else {
            return Err(AcpError::new(acp::INVALID_PARAMS, "Unknown session."));
        };
        let (at, created) = state.report_tool(owner, report);
        let auto = state
            .memory
            .bypass_permissions
            .then(|| auto_approve_option(&options).map(|option| option.id.clone()))
            .flatten();
        if auto.is_none() {
            state.tools[at].prompt = Some(Prompt {
                request: request.clone(),
                options,
                answer: answer.clone(),
            });
        }
        // The card shows at the end of the view of another session.
        let elsewhere = owner != state.viewing;
        state.last_activity = Instant::now();
        let dirty = if std::mem::take(&mut state.quiet) || created || elsewhere || state.concise() {
            Dirty::Chat
        } else {
            Dirty::Tool(at)
        };
        let id = state.tools[at].id.clone();
        (dirty, id, auto)
    };
    if let Some(option_id) = auto {
        let _ = answer.send(Some(option_id));
        page::touch(ctx, &[dirty]);
    } else {
        page::touch(ctx, &[dirty, Dirty::Status, Dirty::Actions]);
    }
    Ok(Asked { id, choice })
}

/// Waits for the choice of the user and makes the reply to the request.
pub fn answer(ctx: &Ctx, Asked { id, choice }: &Asked) -> Value {
    let outcome = match choice.recv() {
        Ok(Some(option)) => {
            // The user may have saved the files while the request waited.
            let files = ctx.lock().files_to_keep_again(id);
            review::keep_texts(ctx, id, files);
            json!({"outcome": "selected", "optionId": option})
        }
        _ => json!({"outcome": "cancelled"}),
    };
    json!({"outcome": outcome})
}

#[cfg(test)]
mod tests {
    use super::auto_approve_option;
    use crate::acp::PermissionOption;

    fn opt(id: &str, kind: &str) -> PermissionOption {
        PermissionOption {
            id: id.into(),
            name: id.into(),
            kind: kind.into(),
        }
    }

    #[test]
    fn prefers_allow_always_then_allow_once() {
        let options = vec![
            opt("deny", "reject_once"),
            opt("once", "allow_once"),
            opt("always", "allow_always"),
        ];
        assert_eq!(
            auto_approve_option(&options).map(|o| o.id.as_str()),
            Some("always")
        );

        let only_once = vec![opt("deny", "reject_once"), opt("once", "allow_once")];
        assert_eq!(
            auto_approve_option(&only_once).map(|o| o.id.as_str()),
            Some("once")
        );

        let only_reject = vec![opt("deny", "reject_once"), opt("never", "reject_always")];
        assert!(auto_approve_option(&only_reject).is_none());
    }
}
