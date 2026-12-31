//! The permission requests of the agent.

use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

use crate::acp::{self, AcpError, PermissionOption};
use crate::page;
use crate::review;
use crate::state::{Ctx, Dirty, Prompt, answer_cancelled};

/// The option that approves a request once. A request to change the mode and one with several such
/// options ask for a decision, so they have none.
fn approval(kind: &str, options: &[PermissionOption]) -> Option<String> {
    let mut once = options.iter().filter(|option| option.kind == "allow_once");
    let option = once.next().filter(|_| kind != "switch_mode")?;
    once.next().is_none().then(|| option.id.clone())
}

/// Switches whether the plugin approves the requests of this chat, also those that wait.
pub fn set_bypass(ctx: &Ctx, on: bool) {
    {
        let mut state = ctx.lock();
        state.bypass = on;
        for tool in state.tools.iter_mut().filter(|_| on) {
            let option =
                (tool.prompt.as_ref()).and_then(|prompt| approval(&tool.kind, &prompt.options));
            if let Some(prompt) = tool.prompt.take_if(|_| option.is_some()) {
                let _ = prompt.answer.send(option);
            }
        }
    }
    page::touch(ctx, &[Dirty::Chat, Dirty::Status, Dirty::Actions]);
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

/// `session/request_permission`: the options appear on the tool call, unless the chat approves
/// its requests.
pub fn ask(ctx: &Ctx, request: &Value, params: &Value) -> Result<Asked, AcpError> {
    let Some((report, options)) = acp::permission_request(params) else {
        return Err(AcpError::new(
            acp::INVALID_PARAMS,
            "A permission request needs a tool call and options.",
        ));
    };
    let (answer, choice) = channel();
    let (dirty, id) = {
        let mut state = ctx.lock();
        let Some(owner) = state.owner_of(&params["sessionId"]) else {
            return Err(AcpError::new(acp::INVALID_PARAMS, "Unknown session."));
        };
        let line = page::working_line(&state);
        let (at, created) = state.report_tool(owner, report);
        let approved = approval(&state.tools[at].kind, &options).filter(|_| state.bypass);
        if approved.is_some() {
            let _ = answer.send(approved);
        } else {
            state.tools[at].prompt = Some(Prompt {
                request: request.clone(),
                options,
                answer,
            });
        }
        // The card shows at the end of the view of another session.
        let elsewhere = owner != state.viewing;
        let moved = page::working_line(&state) != line;
        let dirty = if moved || created || elsewhere || state.concise() {
            Dirty::Chat
        } else {
            Dirty::Tool(at)
        };
        let id = state.tools[at].id.clone();
        (dirty, id)
    };
    page::touch(ctx, &[dirty, Dirty::Status, Dirty::Actions]);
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
    use super::*;

    #[test]
    fn a_request_that_needs_a_decision_is_not_approved() {
        let option = |id: &str, kind: &str| PermissionOption {
            id: id.into(),
            name: id.into(),
            kind: kind.into(),
        };
        let mut options = vec![
            option("always", "allow_always"),
            option("no", "reject_once"),
        ];
        assert_eq!(approval("execute", &options), None);
        options.push(option("once", "allow_once"));
        assert_eq!(approval("execute", &options).as_deref(), Some("once"));
        assert_eq!(approval("switch_mode", &options), None);
        options.push(option("other", "allow_once"));
        assert_eq!(approval("execute", &options), None);
    }
}
