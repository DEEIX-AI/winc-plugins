//! Inline confirmations before an action that discards work.

use crate::chats;
use crate::page;
use crate::review;
use crate::session;
use crate::state::{Confirm, Ctx, Dirty};

/// Draws the part of the page that shows the confirmation.
fn show(ctx: &Ctx) {
    if page::covered(&ctx.lock()) {
        page::render(ctx);
    } else {
        page::touch(ctx, &[Dirty::Review]);
    }
}

/// Closes the chat, after a confirmation when that drops work in progress.
pub fn close_chat(ctx: &Ctx) {
    let ask = {
        let mut state = ctx.lock();
        let ask = state.needs_close_confirm();
        if ask {
            state.confirm = Some(Confirm::CloseChat);
        }
        ask
    };
    if ask {
        show(ctx);
    } else {
        chats::close(ctx);
    }
}

/// Asks before the changes of all files are rejected.
pub fn reject_all(ctx: &Ctx) {
    ctx.lock().confirm = Some(Confirm::RejectAll);
    show(ctx);
}

/// Asks before the custom agent of the setup view is forgotten.
pub fn remove_custom(ctx: &Ctx) {
    ctx.lock().confirm = Some(Confirm::RemoveCustom);
    show(ctx);
}

/// Carries out the action that waits for a confirmation.
pub fn accept(ctx: &Ctx) {
    let Some(confirm) = ctx.lock().confirm.take() else {
        return;
    };
    match confirm {
        Confirm::CloseChat => chats::close(ctx),
        Confirm::RejectAll => {
            page::touch(ctx, &[Dirty::Review]);
            review::reject(ctx, None);
        }
        Confirm::RemoveCustom => session::remove_custom(ctx),
    }
}

/// Drops the action that waits for a confirmation.
pub fn dismiss(ctx: &Ctx) {
    ctx.lock().confirm = None;
    show(ctx);
}
