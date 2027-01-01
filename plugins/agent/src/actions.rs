//! The buttons of a tool call: the diff it reports and the options of a permission request.

use winc_plugin::Cancel;

use crate::acp::Content;
use crate::background;
use crate::page;
use crate::review;
use crate::session::MAX_INPUT;
use crate::state::{Ctx, Dirty, Item};
use crate::text::{ERROR_NO_TERMINAL, ERROR_PASTE, QUOTE_TOO_LONG, UI_CHOOSE_TERMINAL};
use crate::winc;

/// The last part of a path.
pub fn name_of(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

/// Strips a `file://` (or `file://localhost`) URI scheme from `url`, leaving a filesystem path.
fn strip_file_scheme(url: &str) -> (&str, bool) {
    let Some(rest) = url
        .get(..7)
        .filter(|scheme| scheme.eq_ignore_ascii_case("file://"))
        .map(|_| &url[7..])
    else {
        return (url, false);
    };
    if rest.starts_with('/') {
        (rest, true)
    } else if let Some(path) = rest
        .get(..9)
        .filter(|host| host.eq_ignore_ascii_case("localhost"))
        .map(|_| &rest[9..])
        .filter(|after| after.starts_with('/'))
    {
        (path, true)
    } else {
        (url, false)
    }
}

/// The path and the line that the address of a link names, as in `src/main.rs:12`,
/// `src/main.rs:12:5`, `src/main.rs:12-20`, `src/main.rs#L12`, or `file:///path/to/file#L12`.
fn link_target(url: &str) -> (&str, Option<u32>) {
    if let Some((path, lines)) = url.rsplit_once("#L") {
        let digits = lines.split(|c: char| !c.is_ascii_digit()).next();
        return (path, digits.and_then(|line| line.parse().ok()));
    }
    let split = |text| -> Option<(&str, u32)> {
        let (path, number) = str::rsplit_once(text, ':')?;
        let first = number.split('-').next()?;
        Some((path, first.parse().ok()?))
    };
    match split(url) {
        Some((rest, last)) => match split(rest) {
            Some((path, line)) => (path, Some(line)),
            None => (rest, Some(last)),
        },
        None => (url, None),
    }
}

/// Decodes `url` into a filesystem path and an optional 1-based line number.
fn parse_link(url: &str) -> (String, Option<u32>) {
    let (without_scheme, is_file_uri) = strip_file_scheme(url);
    let (raw_path, line) = link_target(without_scheme);
    let decoded = percent_decode(raw_path);
    let bytes = decoded.as_bytes();
    let path = if is_file_uri
        && bytes.len() >= 3
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b':'
    {
        decoded[1..].to_owned()
    } else {
        decoded
    };
    (path, line)
}

/// `text` with its percent escapes decoded, or as it is when they do not make a text.
fn percent_decode(text: &str) -> String {
    let hex = |byte: Option<&u8>| char::from(*byte?).to_digit(16);
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match (hex(bytes.get(at + 1)), hex(bytes.get(at + 2))) {
            (Some(high), Some(low)) if bytes[at] == b'%' => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            _ => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// Opens the file of the folder that a link in a message names.
pub fn open_link(ctx: &Ctx, url: &str) {
    let Some(place) = ctx.lock().workspace.clone() else {
        return;
    };
    let (path, line) = parse_link(url);
    if let Some(file) = place.resolve(&place.join(&path)) {
        winc::open_file(&ctx.host, &place, &file, line.filter(|line| *line > 0));
    }
}

/// Opens the output of the `at`th background task that a message of the shown session names.
pub fn open_output(ctx: &Ctx, message: usize, at: usize) {
    let found = {
        let state = ctx.lock();
        let task = match state.shown_items().get(message) {
            Some(Item::Agent { text, .. } | Item::User(text)) => background::nth(text, at),
            _ => None,
        };
        task.and_then(|task| task.output)
            .zip(state.workspace.clone())
    };
    if let Some((output, place)) = found {
        winc::open_file(&ctx.host, &place, &place.join(&output), None);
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

/// Pastes the command of a tool call into an open terminal without running it. The user chooses
/// the terminal when several are open.
pub fn paste_command(ctx: &Ctx, tool: usize) {
    let command = {
        let state = ctx.lock();
        (state.tools.get(tool))
            .and_then(|tool| page::command_of(&state, tool))
            .map(str::to_owned)
    };
    let Some(command) = command else {
        return;
    };
    let cancel = Cancel::default();
    let paste = || {
        let open = winc::list_terminals(&ctx.host, &cancel)?;
        let chosen = match open.len() {
            0 => {
                winc::notify(&ctx.host, &ctx.tr(ERROR_NO_TERMINAL), false);
                return Ok(());
            }
            1 => Some(0),
            _ => winc::pick_terminal(&ctx.host, &cancel, &ctx.tr(UI_CHOOSE_TERMINAL), &open)?,
        };
        match chosen.and_then(|at| open.get(at)) {
            Some(terminal) => winc::paste_text(&ctx.host, &cancel, terminal.tab, &command),
            None => Ok(()),
        }
    };
    if let Err(error) = paste() {
        let text = ctx.format(ERROR_PASTE, &[("message", &error.message)]);
        winc::notify(&ctx.host, &text, true);
    }
}

/// Answers the permission request of a tool call with its `option`th option. The buttons go away
/// and the input takes the focus.
pub fn choose(ctx: &Ctx, tool: usize, option: usize) {
    let (answer, part) = {
        let mut state = ctx.lock();
        let Some(prompt) = state.tools.get_mut(tool).and_then(|t| t.prompt.take()) else {
            return;
        };
        let answer = match prompt.options.get(option) {
            Some(chosen) => Some((prompt.answer, chosen.id.clone())),
            None => {
                state.tools[tool].prompt = Some(prompt);
                None
            }
        };
        let part = if state.tools[tool].owner == state.viewing && !state.concise() {
            Dirty::Tool(tool)
        } else {
            Dirty::Chat
        };
        (answer, part)
    };
    if let Some((answer, option_id)) = answer {
        let _ = answer.send(Some(option_id));
        page::touch(ctx, &[part, Dirty::Status]);
        page::focus_input(ctx);
    }
}

/// Adds `text` as a quote at the end of the input and puts the caret below it.
pub fn quote(ctx: &Ctx, text: &str) {
    let text = text.trim_matches(['\r', '\n']);
    let input = {
        let mut state = ctx.lock();
        if text.trim().is_empty() || !page::composer_writable(&state) {
            return;
        }
        let mut input = state.input.trim_end().to_owned();
        if !input.is_empty() {
            input.push_str("\n\n");
        }
        for line in text.lines() {
            input.push_str("> ");
            input.push_str(line);
            input.push('\n');
        }
        input.push('\n');
        if input.chars().count() > MAX_INPUT {
            winc::notify(&ctx.host, &ctx.tr(QUOTE_TOO_LONG), true);
            return;
        }
        state.input.clone_from(&input);
        input
    };
    winc::set_input(&ctx.host, page::INPUT, &input);
    page::touch(ctx, &[Dirty::Commands]);
    page::focus_input(ctx);
}

#[cfg(test)]
mod tests {
    use super::parse_link;

    #[test]
    fn parses_plain_and_line_links() {
        assert_eq!(parse_link("src/main.rs"), ("src/main.rs".into(), None));
        assert_eq!(
            parse_link("src/main.rs:12"),
            ("src/main.rs".into(), Some(12))
        );
        assert_eq!(
            parse_link("src/main.rs:12:5"),
            ("src/main.rs".into(), Some(12))
        );
        assert_eq!(
            parse_link("src/main.rs:12-20"),
            ("src/main.rs".into(), Some(12))
        );
        assert_eq!(
            parse_link("src/main.rs#L12"),
            ("src/main.rs".into(), Some(12))
        );
        assert_eq!(
            parse_link("src/main.rs#L12-L20"),
            ("src/main.rs".into(), Some(12))
        );
    }

    #[test]
    fn parses_file_uri_links() {
        assert_eq!(
            parse_link("file:///Users/dev/repo/docs/overview.md"),
            ("/Users/dev/repo/docs/overview.md".into(), None)
        );
        assert_eq!(
            parse_link("file:///Users/dev/repo/src/lib.rs#L42-L50"),
            ("/Users/dev/repo/src/lib.rs".into(), Some(42))
        );
        assert_eq!(
            parse_link("file:///Users/dev/repo/src/lib.rs:42:3"),
            ("/Users/dev/repo/src/lib.rs".into(), Some(42))
        );
        assert_eq!(
            parse_link("FILE://localhost/Users/dev/my%20file.md#L7"),
            ("/Users/dev/my file.md".into(), Some(7))
        );
        assert_eq!(
            parse_link("file:///C:/Users/dev/repo/src/main.rs#L10"),
            ("C:/Users/dev/repo/src/main.rs".into(), Some(10))
        );
        assert_eq!(
            parse_link("file:///C%3A/Users/dev/repo/src/main.rs:10"),
            ("C:/Users/dev/repo/src/main.rs".into(), Some(10))
        );
    }

    #[test]
    fn leaves_non_local_file_uri_untouched() {
        assert_eq!(
            parse_link("file://remote-host/share/file.md"),
            ("file://remote-host/share/file.md".into(), None)
        );
    }
}
