//! The notices about ended background tasks that agents write into their messages as tags.

/// The tags around a notice, as Pi and Claude Code write them.
const TAGS: [&str; 2] = ["background-task-notification", "task-notification"];

/// A background task that has ended.
#[derive(Debug, PartialEq, Eq)]
pub struct Ended {
    pub name: String,
    /// Named like the status of a tool call.
    pub status: &'static str,
    /// Why the task failed.
    pub error: Option<String>,
    /// The file with the output of the task.
    pub output: Option<String>,
}

/// A part of a message.
pub enum Part<'a> {
    Text(&'a str),
    Task(Ended),
}

/// The text between the first `<tag>` and the `</tag>` after it, and where the latter ends.
fn inside<'a>(text: &'a str, tag: &str) -> Option<(&'a str, usize)> {
    let open = format!("<{tag}>");
    let start = text.find(&open)? + open.len();
    let end = start + text[start..].find(&format!("</{tag}>"))?;
    Some((&text[start..end], end + tag.len() + 3))
}

fn ended(body: &str) -> Option<Ended> {
    // The result of a task can hold any text, also these tags.
    let body = body.split("<result>").next()?;
    let field = |tag| {
        let text = inside(body, tag)?.0.trim();
        let text = (text.replace("&lt;", "<").replace("&gt;", ">"))
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&");
        (!text.is_empty()).then_some(text)
    };
    let status = match field("status")?.as_str() {
        "completed" => "completed",
        "failed" => "failed",
        "killed" | "stopped" | "cancelled" => "cancelled",
        _ => return None,
    };
    Some(Ended {
        name: field("task-name").or_else(|| field("summary"))?,
        status,
        error: field("error"),
        output: field("output-file"),
    })
}

/// The parts of a message: the notices and the text around them. Tags in a code block or behind a
/// backtick are text.
pub fn split(text: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(next) = text[at..].find('<').map(|next| at + next) {
        at = next + 1;
        let Some(tag) = TAGS
            .into_iter()
            .find(|tag| (text[at..].strip_prefix(tag)).is_some_and(|rest| rest.starts_with('>')))
        else {
            continue;
        };
        let before = &text[..next];
        if before.ends_with('`') || before.matches("```").count() % 2 == 1 {
            continue;
        }
        let Some((body, end)) = inside(&text[next..], tag) else {
            break;
        };
        if let Some(task) = ended(body) {
            if !text[from..next].trim().is_empty() {
                parts.push(Part::Text(&text[from..next]));
            }
            parts.push(Part::Task(task));
            from = next + end;
            at = from;
        }
    }
    if parts.is_empty() || !text[from..].trim().is_empty() {
        parts.push(Part::Text(&text[from..]));
    }
    parts
}

/// The `n`th notice of a message.
pub fn nth(text: &str, n: usize) -> Option<Ended> {
    let tasks = split(text).into_iter().filter_map(|part| match part {
        Part::Task(task) => Some(task),
        Part::Text(_) => None,
    });
    tasks.into_iter().nth(n)
}
