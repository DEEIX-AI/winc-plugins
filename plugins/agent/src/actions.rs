//! The buttons of a tool call: the diff it reports and the options of a permission request.

use crate::acp::Content;
use crate::page;
use crate::review;
use crate::state::{Ctx, Dirty};
use crate::winc;

/// The last part of a path.
pub fn name_of(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

/// The path and the line that the address of a link names, as in `src/main.rs:12`,
/// `src/main.rs:12:5` or `src/main.rs#L12`.
fn link_target(url: &str) -> (&str, Option<u32>) {
    if let Some((path, lines)) = url.rsplit_once("#L") {
        let digits = lines.split(|c: char| !c.is_ascii_digit()).next();
        return (path, digits.and_then(|line| line.parse().ok()));
    }
    let split = |text| -> Option<(&str, u32)> {
        let (path, number) = str::rsplit_once(text, ':')?;
        Some((path, number.parse().ok()?))
    };
    match split(url) {
        Some((rest, last)) => match split(rest) {
            Some((path, line)) => (path, Some(line)),
            None => (rest, Some(last)),
        },
        None => (url, None),
    }
}

/// Opens the file of the folder that a link in a message names.
pub fn open_link(ctx: &Ctx, url: &str) {
    let Some(place) = ctx.lock().workspace.clone() else {
        return;
    };
    let (path, line) = link_target(url);
    if let Some(file) = place.resolve(&place.join(path)) {
        winc::open_file(&ctx.host, &place, &file, line.filter(|line| *line > 0));
    }
}

/// Opens the diff that a tool call reports for its `at`th file.
pub fn tool_diff(ctx: &Ctx, tool: usize, at: usize) {
    let found = {
        let state = ctx.lock();
        state.tools.get(tool).and_then(|tool| {
            tool.content
                .iter()
                .filter_map(|content| match content {
                    Content::Diff { path, old, new } => {
                        Some((path.clone(), old.clone(), new.clone()))
                    }
                    _ => None,
                })
                .nth(at)
        })
    };
    if let Some((path, old, new)) = found {
        review::tool_diff(ctx, &path, old.as_deref().unwrap_or_default(), &new);
    }
}

/// Answers the permission request of a tool call with its `option`th option. The buttons go away
/// and the input takes the focus.
pub fn choose(ctx: &Ctx, tool: usize, option: usize) {
    let answer = {
        let mut state = ctx.lock();
        let Some(prompt) = state.tools.get_mut(tool).and_then(|t| t.prompt.take()) else {
            return;
        };
        match prompt.options.get(option) {
            Some(chosen) => Some((prompt.answer, chosen.id.clone())),
            None => {
                state.tools[tool].prompt = Some(prompt);
                None
            }
        }
    };
    if let Some((answer, option_id)) = answer {
        let _ = answer.send(Some(option_id));
        page::touch(ctx, &[Dirty::Tool(tool), Dirty::Status]);
        page::focus_input(ctx);
    }
}
