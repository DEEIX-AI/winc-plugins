//! The rows of background tasks that have ended.

use super::tools::{status_name, tool_row};
use super::*;
use crate::background::{self, Ended, Part};

/// The row of a task, which opens the output of the task when it has a file.
fn task_node(ctx: &Ctx, id: String, task: &Ended) -> Value {
    let click = task.output.is_some().then_some(id.as_str());
    let tip = match &task.output {
        Some(output) => format!("{}\n{output}", task.name),
        None => task.name.clone(),
    };
    let name = cut_line(&task.name, NAME_WIDTH);
    let title = match task.status {
        "failed" => span(name, Some("ansi:red")),
        _ => span(name, None),
    };
    let row = tool_row(
        click,
        vec![
            icons::kind("background", &tip, click),
            json!({"type": "text", "spans": [title]}),
            icons::status(task.status, &status_name(ctx, task.status), click),
        ],
    );
    let Some(error) = &task.error else {
        return row;
    };
    json!({"type": "box", "gap": 2, "children": [row, inset(30, muted(cut(error, MAX_TEXT)))]})
}

/// The nodes of a message with notices about tasks, `None` for one without. `at` is the index of
/// the message in the session that is shown.
pub(super) fn message_parts(ctx: &Ctx, at: usize, text: &str) -> Option<Vec<Value>> {
    let parts = background::split(text);
    if !parts.iter().any(|part| matches!(part, Part::Task(_))) {
        return None;
    }
    let mut tasks = 0;
    let nodes = parts.iter().map(|part| match part {
        Part::Text(text) => json!({"type": "markdown", "source": clip(text, MAX_REPLY)}),
        Part::Task(task) => {
            tasks += 1;
            task_node(ctx, format!("bg:{at}:{}", tasks - 1), task)
        }
    });
    Some(nodes.collect())
}
