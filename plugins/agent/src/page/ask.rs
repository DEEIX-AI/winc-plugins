//! The card with a question of the agent.

use super::*;
use crate::ask::{Kind, Question};

/// A choice as a button over the whole width, with its description below the title.
fn choice_node(question: &Question, at: usize, index: usize) -> Value {
    let field = &question.fields[at];
    let choice = &field.choices[index];
    let picked = field.picked.contains(&index);
    let mut lines = vec![json!({"type": "text", "text": cut(&choice.title, MAX_TEXT)})];
    if !choice.description.is_empty() {
        lines.push(muted(cut(&choice.description, MAX_TEXT)));
    }
    json!({
        "type": "box",
        "id": format!("askp:{}:{at}:{index}", question.id),
        "style": "card",
        "click": true,
        "activate": true,
        "selected": picked,
        "gap": 2,
        "children": lines,
    })
}

pub(super) fn ask_node(ctx: &Ctx, question: &Question) -> Value {
    let id = question.id;
    let mut children = Vec::new();
    if !question.message.trim().is_empty() {
        children.push(bold(cut(question.message.trim(), MAX_TEXT)));
    }
    for (at, field) in question.fields.iter().enumerate() {
        let mut parts = Vec::new();
        if !field.note {
            if !field.title.is_empty() {
                parts.push(json!({"type": "text", "text": cut(&field.title, MAX_TEXT)}));
            }
            if !field.description.is_empty() {
                parts.push(muted(cut(&field.description, MAX_TEXT)));
            }
        }
        if matches!(field.kind, Kind::One | Kind::Many) {
            parts.extend((0..field.choices.len()).map(|index| choice_node(question, at, index)));
        } else {
            let hint = if field.note {
                ctx.tr(UI_OTHER_ANSWER)
            } else {
                ctx.tr(UI_ANSWER)
            };
            parts.push(json!({
                "type": "input",
                "id": format!("askt:{id}:{at}"),
                "kind": if field.secret { "password" } else { "text" },
                "placeholder": hint,
                "value": field.text,
            }));
        }
        children.push(json!({"type": "box", "gap": 4, "children": parts}));
    }
    let ready = question.content().is_some();
    let mut buttons = Vec::new();
    if ready || !question.quick() {
        let send = button(format!("asks:{id}"), ctx.tr(UI_SEND), true);
        buttons.push(disabled(send, !ready));
    }
    let skip = (format!("askx:{id}"), ctx.tr(UI_SKIP));
    // The edge of a lone button lines up with the choices.
    buttons.push(if buttons.is_empty() {
        button(skip.0, skip.1, false)
    } else {
        subtle_button(skip.0, skip.1)
    });
    children.push(json!({"type": "box", "direction": "row", "gap": 8, "children": buttons}));
    json!({
        "type": "box",
        "id": format!("ask{id}"),
        "style": "card",
        "gap": 8,
        "children": children,
    })
}
