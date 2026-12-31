//! The questions of the agent, which the user answers with buttons and text.

use std::sync::mpsc::{Receiver, Sender, channel};

use serde_json::{Map, Number, Value, json};

use crate::acp::{self, AcpError};
use crate::page;
use crate::state::{Ctx, Dirty, Owner, State};
use crate::text::{UI_NO, UI_YES};

/// An entry to choose from.
pub struct Choice {
    value: Value,
    pub title: String,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One of the choices.
    One,
    /// Any number of the choices.
    Many,
    Text,
    Number,
}

pub struct Field {
    key: String,
    pub title: String,
    pub description: String,
    pub kind: Kind,
    required: bool,
    /// Whether the text is an own answer to the field before it.
    pub note: bool,
    pub secret: bool,
    pub choices: Vec<Choice>,
    pub picked: Vec<usize>,
    pub text: String,
}

impl Field {
    /// The answer, `None` when there is none and an error when the text is not a number.
    fn answer(&self) -> Result<Option<Value>, ()> {
        let text = self.text.trim();
        let mut picked = self.picked.iter().map(|at| self.choices[*at].value.clone());
        Ok(match self.kind {
            Kind::One => picked.next(),
            Kind::Many if self.picked.is_empty() => None,
            Kind::Many => Some(picked.collect()),
            _ if text.is_empty() => None,
            Kind::Text => Some(json!(text)),
            Kind::Number => Some(Value::Number(text.parse::<Number>().map_err(|_| ())?)),
        })
    }
}

pub struct Question {
    pub id: u64,
    /// The id of the request.
    request: Value,
    pub owner: Owner,
    /// Whether the agent waits for the answer before it goes on.
    pub blocks: bool,
    pub message: String,
    pub fields: Vec<Field>,
    answer: Sender<Value>,
}

impl Question {
    /// Whether a click on a choice answers the question: it asks for one choice only.
    pub fn quick(&self) -> bool {
        let mut fields = self.fields.iter().filter(|field| !field.note);
        fields.next().is_some_and(|field| field.kind == Kind::One) && fields.next().is_none()
    }

    /// The answers for the agent, `None` as long as a required one is missing.
    pub fn content(&self) -> Option<Value> {
        let mut content = Map::new();
        for (at, field) in self.fields.iter().enumerate() {
            match field.answer().ok()? {
                Some(value) => {
                    content.insert(field.key.clone(), value);
                }
                None => {
                    let note = self.fields.get(at + 1).filter(|next| next.note);
                    if field.required && note.is_none_or(|note| note.text.trim().is_empty()) {
                        return None;
                    }
                }
            }
        }
        (self.fields.is_empty() || !content.is_empty()).then_some(Value::Object(content))
    }
}

fn choices(schema: &Value) -> Option<Vec<Choice>> {
    let titled = schema["oneOf"].as_array().or(schema["anyOf"].as_array());
    if let Some(titled) = titled {
        let entries = titled.iter().map(|entry| {
            let value = entry["const"].as_str()?;
            Some(Choice {
                value: json!(value),
                title: entry["title"].as_str().unwrap_or(value).to_owned(),
                description: entry["description"].as_str().unwrap_or_default().to_owned(),
            })
        });
        return entries.collect();
    }
    let names = &schema["enumNames"];
    let entries = schema["enum"].as_array()?.iter().enumerate();
    entries
        .map(|(at, value)| {
            let value = value.as_str()?;
            Some(Choice {
                value: json!(value),
                title: names[at].as_str().unwrap_or(value).to_owned(),
                description: String::new(),
            })
        })
        .collect()
}

/// The fields of a form, `None` when one has a type that the page cannot show.
fn fields(schema: &Value, yes_no: [String; 2]) -> Option<Vec<Field>> {
    let required = schema["required"].as_array();
    let mut fields: Vec<Field> = Vec::new();
    for (key, property) in schema["properties"].as_object()? {
        let text = |name: &str| property[name].as_str().unwrap_or_default().to_owned();
        let (kind, choices) = match property["type"].as_str()? {
            "string" => match choices(property) {
                Some(choices) => (Kind::One, choices),
                None => (Kind::Text, Vec::new()),
            },
            "array" => (Kind::Many, choices(&property["items"])?),
            "boolean" => {
                let entries = [true, false].into_iter().zip(yes_no.clone());
                let entries = entries.map(|(value, title)| Choice {
                    value: json!(value),
                    title,
                    description: String::new(),
                });
                (Kind::One, entries.collect())
            }
            "number" | "integer" => (Kind::Number, Vec::new()),
            _ => return None,
        };
        let asked = &property["_meta"]["codex"];
        let note = fields.last().is_some_and(|last| {
            kind == Kind::Text
                && !last.choices.is_empty()
                && (*key == format!("{}_custom", last.key) || asked["questionId"] == last.key)
        });
        let default = &property["default"];
        let preset = |choice: &Choice| match default.as_array() {
            Some(values) => values.contains(&choice.value),
            None => *default == choice.value,
        };
        let picked = choices.iter().enumerate();
        fields.push(Field {
            key: key.clone(),
            title: text("title"),
            description: text("description"),
            kind,
            required: required.is_some_and(|keys| keys.iter().any(|known| known == key)),
            note,
            secret: asked["isSecret"] == true,
            picked: picked
                .filter_map(|(at, choice)| preset(choice).then_some(at))
                .collect(),
            choices,
            text: match default {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                _ => String::new(),
            },
        });
    }
    Some(fields)
}

/// `elicitation/create`: the question appears at the end of the chat. The answer arrives later.
pub fn ask(ctx: &Ctx, request: &Value, params: &Value) -> Result<Receiver<Value>, AcpError> {
    let yes_no = [ctx.tr(UI_YES), ctx.tr(UI_NO)];
    let fields = (params["mode"] == "form")
        .then(|| fields(&params["requestedSchema"], yes_no))
        .flatten();
    let Some(fields) = fields else {
        return Err(AcpError::new(
            acp::INVALID_PARAMS,
            "The form cannot be shown.",
        ));
    };
    let (answer, reply) = channel();
    {
        let mut state = ctx.lock();
        let Some(owner) = state.owner_of(&params["sessionId"]) else {
            return Err(AcpError::new(acp::INVALID_PARAMS, "Unknown session."));
        };
        state.next_id += 1;
        let id = state.next_id;
        state.questions.push(Question {
            id,
            request: request.clone(),
            owner,
            blocks: params["_meta"]["codex"]["delivery"] != "async",
            message: params["message"].as_str().unwrap_or_default().to_owned(),
            fields,
            answer,
        });
    }
    redraw(ctx);
    Ok(reply)
}

/// Waits for the answer of the user. A question that is dropped counts as cancelled.
pub fn answer(reply: &Receiver<Value>) -> Value {
    reply.recv().unwrap_or_else(|_| json!({"action": "cancel"}))
}

fn redraw(ctx: &Ctx) {
    page::touch(ctx, &[Dirty::Chat, Dirty::Status, Dirty::Actions]);
}

fn find(state: &mut State, id: usize) -> Option<&mut Question> {
    let mut questions = state.questions.iter_mut();
    questions.find(|question| question.id == id as u64)
}

/// Removes a question that the agent has withdrawn.
pub fn withdraw(ctx: &Ctx, generation: u64, request: &Value) {
    {
        let mut state = ctx.lock();
        if state.generation != generation {
            return;
        }
        state.questions.retain(|known| known.request != *request);
    }
    redraw(ctx);
}

/// Picks a choice or takes it back. The click answers a question that asks for one choice only.
pub fn pick(ctx: &Ctx, id: usize, field: usize, choice: usize) {
    let quick = {
        let mut state = ctx.lock();
        let Some(question) = find(&mut state, id) else {
            return;
        };
        let quick = question.quick();
        let Some(field) = (question.fields.get_mut(field)).filter(|f| choice < f.choices.len())
        else {
            return;
        };
        let known = field.picked.iter().position(|picked| *picked == choice);
        match known {
            _ if quick => field.picked = vec![choice],
            Some(at) => {
                field.picked.remove(at);
            }
            None if field.kind == Kind::One => field.picked = vec![choice],
            None => {
                field.picked.push(choice);
                field.picked.sort_unstable();
            }
        }
        quick
    };
    if quick {
        send(ctx, id);
    } else {
        redraw(ctx);
    }
}

/// Takes over the text of a field.
pub fn typed(ctx: &Ctx, id: usize, field: usize, text: &str) {
    let changed = {
        let mut state = ctx.lock();
        let Some(question) = find(&mut state, id) else {
            return;
        };
        let complete = question.content().is_some();
        if let Some(field) = question.fields.get_mut(field) {
            text.clone_into(&mut field.text);
        }
        complete != question.content().is_some()
    };
    if changed {
        redraw(ctx);
    }
}

/// Sends the answers once none is missing.
pub fn send(ctx: &Ctx, id: usize) {
    let content = find(&mut ctx.lock(), id).and_then(|question| question.content());
    if let Some(content) = content {
        reply(ctx, id, json!({"action": "accept", "content": content}));
    }
}

/// Leaves the question without an answer.
pub fn skip(ctx: &Ctx, id: usize) {
    reply(ctx, id, json!({"action": "decline"}));
}

fn reply(ctx: &Ctx, id: usize, value: Value) {
    {
        let mut state = ctx.lock();
        let at = state.questions.iter().position(|q| q.id == id as u64);
        let Some(at) = at else {
            return;
        };
        let _ = state.questions.remove(at).answer.send(value);
    }
    redraw(ctx);
}
