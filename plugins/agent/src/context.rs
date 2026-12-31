//! Code that the user adds from the editor to the next message. Each non-empty selection of the
//! active document becomes an item with its text and where it comes from, and the text of the
//! message names it. The agent receives an item as an embedded resource, or as text when it takes
//! no embedded context.

use serde_json::{Value, json};
use winc_plugin::Cancel;

use crate::actions::name_of;
use crate::state::{ContextItem, Ctx, Dirty, State, Workspace};
use crate::text::*;
use crate::winc::{self, Document, Position};
use crate::{attach, page};

/// The most items in one message.
const MAX_ITEMS: usize = 8;
/// The most bytes of text in one item and in all items of a message.
const MAX_ITEM_BYTES: usize = 64 * 1024;
const MAX_TOTAL_BYTES: usize = 256 * 1024;

/// Why an item is not added.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Count,
    ItemSize,
    TotalSize,
}

impl ContextItem {
    /// The last selected line. A selection that ends at the start of a line does not include it.
    pub fn last_line(&self) -> usize {
        if self.end.column == 1 && self.end.line > self.start.line {
            self.end.line - 1
        } else {
            self.end.line
        }
    }

    /// `name` with the selected lines, such as `main.rs:12-30`, or as it is for a whole file.
    fn with_lines(&self, name: &str) -> String {
        if self.start.line == 0 {
            return name.to_owned();
        }
        let (first, last) = (self.start.line, self.last_line());
        if first == last {
            format!("{name}:{first}")
        } else {
            format!("{name}:{first}-{last}")
        }
    }

    /// The name of the item in the text of a message.
    pub fn mark(&self) -> String {
        format!("[{}]", self.label)
    }

    /// The URI of the selected lines or attached file. The agent runs on the machine that holds
    /// the document.
    fn uri(&self) -> String {
        let lines = if self.start.line == 0 {
            String::new()
        } else {
            format!("#L{}-L{}", self.start.line, self.last_line())
        };
        match &self.path {
            Some(path) => format!("{}{lines}", file_uri(path)),
            None => format!("untitled:{}{lines}", percent_encode(&self.name)),
        }
    }

    /// The block that sends the item to an agent that takes no embedded context.
    fn text_block(&self) -> String {
        let place = self.path.as_deref().unwrap_or(&self.name);
        let longest = self
            .text
            .split(|c| c != '`')
            .map(str::len)
            .max()
            .unwrap_or_default();
        let fence = "`".repeat(longest.max(2) + 1);
        if self.start.line == 0 {
            return format!(
                "<file>\nLocation: {place}\n{fence}{}\n{}\n{fence}\n</file>",
                self.language, self.text
            );
        }
        let (first, last) = (self.start.line, self.last_line());
        let lines = if first == last {
            first.to_string()
        } else {
            format!("{first}-{last}")
        };
        format!(
            "<selection>\nLocation: {place}\nLines: {lines}\n{fence}{}\n{}\n{fence}\n</selection>",
            self.language, self.text
        )
    }
}

/// The blocks of a prompt for `items`: resources when the agent takes embedded context, else
/// text.
pub fn blocks(items: &[ContextItem], embedded: bool) -> Vec<Value> {
    items
        .iter()
        .map(|item| {
            if embedded {
                json!({
                    "type": "resource",
                    "resource": {"uri": item.uri(), "mimeType": "text/plain", "text": item.text},
                })
            } else {
                json!({"type": "text", "text": item.text_block()})
            }
        })
        .collect()
}

/// The `file://` URI of the absolute path `path`.
fn file_uri(path: &str) -> String {
    let drive = path.as_bytes();
    let windows = drive.len() >= 3 && drive[0].is_ascii_alphabetic() && drive[1] == b':';
    let path = if windows {
        format!("/{}", path.replace('\\', "/"))
    } else {
        path.to_owned()
    };
    format!("file://{}", percent_encode(&path))
}

/// The text with the bytes that a URI does not allow written as `%XX`.
fn percent_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// The byte offset of `at` in `text`. A column past the end of its line is the end of the line.
/// `None` when the line does not exist.
fn offset(text: &str, at: Position) -> Option<usize> {
    let mut line_start = 0;
    for _ in 1..at.line {
        line_start += text[line_start..].find('\n')? + 1;
    }
    let rest = &text[line_start..];
    let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
    let within = line
        .char_indices()
        .map(|(at, _)| at)
        .nth(at.column.checked_sub(1)?)
        .unwrap_or(line.len());
    Some(line_start + within)
}

/// The text between two places of `text`, in either order. Lines and columns start at 1 and
/// columns count Unicode scalar values. `None` when the range is empty or outside the text.
fn selected_text(text: &str, a: Position, b: Position) -> Option<&str> {
    let (start, end) = (a.min(b), a.max(b));
    let selected = text.get(offset(text, start)?..offset(text, end)?)?;
    (!selected.is_empty()).then_some(selected)
}

/// The file and the line of the caret in `document`, such as `src/main.rs:12`. The path is
/// relative to the folder of the window when the file lies in it. `None` for an unsaved document.
fn caret_reference(ctx: &Ctx, document: &Document) -> Option<String> {
    let path = document.path.as_ref()?;
    let (_, caret) = document.selections.first()?;
    let name = match &ctx.lock().workspace {
        Some(root) => attach::name_in(root, path),
        None => path.clone(),
    };
    Some(format!("{name}:{}", caret.line))
}

/// Lets the items follow the text of the input: one that the text no longer names leaves the
/// message, and one that it names again comes back. The value tells whether an item did either.
pub fn follow(state: &mut State) -> bool {
    let input = &state.input;
    let changed = attach::follow_names(
        (&mut state.context, &mut state.unnamed_context),
        MAX_ITEMS,
        |item| input.contains(&item.mark()),
        |item| &mut item.named,
    );
    state.context.sort_by_key(|item| item.id);
    changed
}

/// Removes all items and their names from the message being written. The value tells whether
/// there were any.
pub fn clear(state: &mut State) -> bool {
    state.unnamed_context.clear();
    let items = std::mem::take(&mut state.context);
    for item in &items {
        state.input = attach::without(&state.input, &item.mark());
    }
    !items.is_empty()
}

/// Takes the items of the message `text` that is about to be sent, in the order in which it
/// names them.
pub fn take(state: &mut State, text: &str) -> Vec<ContextItem> {
    text.clone_into(&mut state.input);
    follow(state);
    state.unnamed_context.clear();
    let mut items = std::mem::take(&mut state.context);
    items.sort_by_key(|item| text.find(&item.mark()).unwrap_or(usize::MAX));
    items
}

/// The labels of the items that the message `text` does not name.
pub fn unnamed(items: &[ContextItem], text: &str) -> Vec<String> {
    let unnamed = items.iter().filter(|item| !text.contains(&item.mark()));
    unnamed.map(|item| item.label.clone()).collect()
}

/// Adds the selections of the active document to the message being written, or the file and line
/// of the caret when nothing is selected. A notice tells when there is nothing to add and why a
/// selection is not added, once for each reason.
pub fn add_selection(ctx: &Ctx) {
    let document = match winc::get_document(&ctx.host, &Cancel::default()) {
        Ok(document) => document,
        Err(error) => {
            let text = ctx.format(CONTEXT_FAILED, &[("message", &error.message)]);
            winc::notify(&ctx.host, &text, true);
            return;
        }
    };
    let mut found = false;
    let mut marks = Vec::new();
    let mut reasons: Vec<Refusal> = Vec::new();
    if let Some(document) = &document {
        for &(a, b) in &document.selections {
            let Some(text) = selected_text(&document.text, a, b) else {
                continue;
            };
            found = true;
            match add(ctx, document, (a.min(b), a.max(b)), text) {
                Ok(mark) => marks.extend(mark),
                Err(reason) if !reasons.contains(&reason) => reasons.push(reason),
                Err(_) => {}
            }
        }
    }
    if !found {
        let line = document
            .as_ref()
            .and_then(|document| caret_reference(ctx, document));
        if let Some(line) = line {
            attach::insert(ctx, &[line]);
            winc::notify(&ctx.host, &ctx.tr(CONTEXT_ADDED), false);
        } else {
            winc::notify(&ctx.host, &ctx.tr(CONTEXT_NONE), true);
        }
    }
    notify_refusals(ctx, &reasons);
    if !marks.is_empty() {
        page::touch(ctx, &[Dirty::Attachments]);
        attach::append(ctx, &marks);
        // The panel may be collapsed, which Winc does not report.
        winc::notify(&ctx.host, &ctx.tr(CONTEXT_ADDED), false);
    }
}

/// Adds dropped local text files to the message being written. The value names them in the text,
/// with the path relative to `root` for a folder or another file that is not text.
pub fn add_files(ctx: &Ctx, root: &Workspace, paths: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    let mut reasons: Vec<Refusal> = Vec::new();
    let local = Workspace::local("");
    let place = if root.host.is_some() { root } else { &local };
    for path in paths {
        let text = match winc::read_file(&ctx.host, &Cancel::default(), place, (path, true)) {
            Ok(Some(text)) => text,
            _ => {
                names.push(attach::name_in(root, path));
                continue;
            }
        };
        let resolved = root.resolve(path).unwrap_or_else(|| path.clone());
        let name = name_of(&resolved);
        let zero = Position { line: 0, column: 0 };
        match add_raw(
            ctx,
            0,
            name,
            Some(resolved),
            String::new(),
            (zero, zero),
            &text,
        ) {
            Ok(mark) => names.extend(mark),
            Err(reason) => {
                if !reasons.contains(&reason) {
                    reasons.push(reason);
                }
            }
        }
    }
    notify_refusals(ctx, &reasons);
    page::touch(ctx, &[Dirty::Attachments]);
    names
}

fn notify_refusals(ctx: &Ctx, reasons: &[Refusal]) {
    for reason in reasons {
        let text = match reason {
            Refusal::Count => ctx.format(CONTEXT_LIMIT, &[("count", &MAX_ITEMS.to_string())]),
            Refusal::ItemSize => ctx.format(
                CONTEXT_TOO_LARGE,
                &[("size", &(MAX_ITEM_BYTES / 1024).to_string())],
            ),
            Refusal::TotalSize => ctx.format(
                CONTEXT_TOTAL,
                &[("size", &(MAX_TOTAL_BYTES / 1024).to_string())],
            ),
        };
        winc::notify(&ctx.host, &text, true);
    }
}

/// Adds the selected `text` between `start` and `end` of `document`. The result is the name of
/// the item in the text, or `None` when the same range of the document is already in the message.
fn add(
    ctx: &Ctx,
    document: &Document,
    (start, end): (Position, Position),
    text: &str,
) -> Result<Option<String>, Refusal> {
    let name = match &document.path {
        Some(path) => name_of(path),
        None => document.name.clone(),
    };
    add_raw(
        ctx,
        document.id,
        name,
        document.path.clone(),
        document.language.clone(),
        (start, end),
        text,
    )
}

fn add_raw(
    ctx: &Ctx,
    document: u64,
    name: String,
    path: Option<String>,
    language: String,
    (start, end): (Position, Position),
    text: &str,
) -> Result<Option<String>, Refusal> {
    let mut state = ctx.lock();
    let known = |item: &ContextItem| {
        if start.line == 0 {
            item.start.line == 0 && item.path == path && item.name == name
        } else {
            item.document == document && item.start == start && item.end == end
        }
    };
    if state.context.iter().any(known) {
        return Ok(None);
    }
    if state.context.len() >= MAX_ITEMS {
        return Err(Refusal::Count);
    }
    if text.len() > MAX_ITEM_BYTES {
        return Err(Refusal::ItemSize);
    }
    let total: usize = state.context.iter().map(|item| item.text.len()).sum();
    if total + text.len() > MAX_TOTAL_BYTES {
        return Err(Refusal::TotalSize);
    }
    state.next_id += 1;
    let id = state.next_id;
    let mut item = ContextItem {
        id,
        document,
        name,
        path,
        language,
        start,
        end,
        text: text.to_owned(),
        label: String::new(),
        named: false,
    };
    item.label = free_label(&state, &item);
    let mark = item.mark();
    state.unnamed_context.retain(|old| old.label != item.label);
    state.context.push(item);
    Ok(Some(mark))
}

/// The label of the new `item`: its name and lines, with the path when another item of the
/// message has the same, and with a number when that is taken too.
fn free_label(state: &State, item: &ContextItem) -> String {
    let path = item.path.as_deref().unwrap_or(&item.name);
    let path = match &state.workspace {
        Some(root) => attach::name_in(root, path),
        None => path.to_owned(),
    };
    let long = item.with_lines(&path);
    let numbered = (2..).map(|number| format!("{long} #{number}"));
    [item.with_lines(&item.name), long.clone()]
        .into_iter()
        .chain(numbered)
        .find(|label| state.context.iter().all(|item| item.label != *label))
        .unwrap_or_default()
}

/// Removes the item `id` and its name from the message being written.
pub fn remove(ctx: &Ctx, id: u64) {
    let text = {
        let mut state = ctx.lock();
        let Some(at) = state.context.iter().position(|item| item.id == id) else {
            return;
        };
        let item = state.context.remove(at);
        state.input = attach::without(&state.input, &item.mark());
        state.unnamed_context.push(item);
        state.input.clone()
    };
    winc::set_input(&ctx.host, page::INPUT, &text);
    page::touch(ctx, &[Dirty::Attachments]);
}

#[cfg(test)]
mod tests {
    use super::selected_text;
    use crate::winc::Position;

    fn at(line: usize, column: usize) -> Position {
        Position { line, column }
    }

    #[test]
    fn columns_count_scalar_values_and_ranges_may_be_reversed_or_span_lines() {
        let text = "let s = \"héllo 世界\";\nfn f() {\n    one();\n}\n";
        assert_eq!(
            selected_text(text, at(1, 10), at(1, 18)),
            Some("héllo 世界")
        );
        assert_eq!(
            selected_text(text, at(1, 18), at(1, 10)),
            Some("héllo 世界")
        );
        assert_eq!(
            selected_text(text, at(1, 18), at(3, 5)),
            Some("\";\nfn f() {\n    ")
        );
        assert_eq!(selected_text(text, at(2, 4), at(2, 4)), None);
        assert_eq!(selected_text(text, at(9, 1), at(9, 3)), None);
    }
}
