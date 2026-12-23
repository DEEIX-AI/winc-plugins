//! The permission requests of the agent.

use std::sync::mpsc::channel;
use std::time::Instant;

use serde_json::{Value, json};

use crate::acp::{self, AcpError};
use crate::page;
use crate::review;
use crate::state::{Ctx, Dirty, Prompt, answer_cancelled};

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

/// `session/request_permission`: the options appear on the tool call and the reply waits for
/// the user.
pub fn answer(ctx: &Ctx, request: &Value, params: &Value) -> Result<Value, AcpError> {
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
        let (at, created) = state.report_tool(owner, report);
        state.tools[at].prompt = Some(Prompt {
            request: request.clone(),
            options,
            answer,
        });
        // The card shows at the end of the view of another session.
        let elsewhere = owner != state.viewing;
        state.last_activity = Instant::now();
        let dirty = if std::mem::take(&mut state.quiet) || created || elsewhere {
            Dirty::Chat
        } else {
            Dirty::Tool(at)
        };
        let id = state.tools[at].id.clone();
        (dirty, id)
    };
    page::touch(ctx, &[dirty, Dirty::Status, Dirty::Actions]);
    let outcome = match choice.recv() {
        Ok(Some(option)) => {
            // The user may have saved the files while the request waited.
            let files = ctx.lock().files_to_keep_again(&id);
            review::keep_texts(ctx, &id, files);
            json!({"outcome": "selected", "optionId": option})
        }
        _ => json!({"outcome": "cancelled"}),
    };
    Ok(json!({"outcome": outcome}))
}
