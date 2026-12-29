//! Inline SVG icons for the thread and the nodes that draw them.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::agents::{AgentInfo, FALLBACK_ICON, is_custom};

/// The size of a small icon in the thread. The extra height centres it on a line of text.
const SMALL: (u32, u32) = (16, 20);
/// The size of the faded icon in the empty chat and its opacity.
const BACKGROUND: u32 = 96;
const FADE: &str = "0.2";
/// The opacity of the parts of a tool row that need no attention.
const CALM: &str = "0.55";
/// The colour of agents without a brand colour of their own.
const NEUTRAL: &str = "#8b8f98";

/// Brand colours by registry id.
const BRANDS: &[(&str, &str)] = &[
    ("claude-acp", "#d97757"),
    ("codex-acp", "#10a37f"),
    ("gemini", "#4285f4"),
    ("github-copilot-cli", "#8957e5"),
    ("cursor", "#f54e00"),
    ("qwen-code", "#615ced"),
    ("kimi-code", "#1783ff"),
    ("amp-acp", "#ff5543"),
    ("mistral-vibe", "#fa520f"),
    ("gitlab-duo", "#fc6d26"),
    ("kiro", "#9046ff"),
];

fn wrap(body: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -2 16 20" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"#
    )
}

const CHIP: &str = r#"<rect x="4" y="4" width="8" height="8" rx="1.5"/><path d="M6.5 1.75v2.25M9.5 1.75v2.25M6.5 12v2.25M9.5 12v2.25M1.75 6.5H4M1.75 9.5H4M12 6.5h2.25M12 9.5h2.25"/>"#;

/// The drawing for the kind of a tool call.
fn kind_body(kind: &str) -> &'static str {
    match kind {
        "read" => {
            r#"<path d="M4 1.75h5l3 3v9.5H4z"/><path d="M9 1.75v3h3"/><path d="M6 8h4M6 10.5h4"/>"#
        }
        "edit" => {
            r#"<path d="M2.5 13.5l.7-3L11 2.7a1.4 1.4 0 0 1 2 0l.3.3a1.4 1.4 0 0 1 0 2L5.5 12.8z"/><path d="M9.5 4.2l2.3 2.3"/>"#
        }
        "delete" => {
            r#"<path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5M6.8 7v4M9.2 7v4"/>"#
        }
        "move" => r#"<path d="M2.5 8h10M9 4.5L12.5 8 9 11.5"/>"#,
        "search" => r#"<circle cx="7" cy="7" r="4.25"/><path d="M10.2 10.2l3.3 3.3"/>"#,
        "execute" => r#"<path d="M3.25 4.25l3.75 3.75-3.75 3.75M8.25 11.75h4.5"/>"#,
        "background" => {
            r#"<rect x="2.5" y="3" width="11" height="10" rx="1.5"/><path d="M5 6.25l2 1.75-2 1.75M8.5 9.75h2.5"/>"#
        }
        "subagent" => {
            r#"<rect x="2.75" y="5.25" width="10.5" height="8" rx="2"/><path d="M8 5.25V2.5M6 9v.5M10 9v.5"/>"#
        }
        "think" => {
            r#"<path d="M8 2.5a4 4 0 0 0-2.2 7.3V11h4.4V9.8A4 4 0 0 0 8 2.5zM6.2 13.5h3.6"/>"#
        }
        "fetch" => {
            r#"<circle cx="8" cy="8" r="5.5"/><path d="M2.5 8h11M8 2.5c1.8 1.7 1.8 9.3 0 11M8 2.5c-1.8 1.7-1.8 9.3 0 11"/>"#
        }
        "switch_mode" => {
            r#"<path d="M3 5.5h9.5M10 3l2.5 2.5L10 8M13 10.5H3.5M6 8l-2.5 2.5L6 13"/>"#
        }
        _ => r#"<path d="M3.5 8h.01M8 8h.01M12.5 8h.01"/>"#,
    }
}

/// The drawing for the status of a tool call.
fn status_body(status: &str) -> &'static str {
    match status {
        "in_progress" => r#"<path d="M8 2.5a5.5 5.5 0 1 0 5.5 5.5"/>"#,
        "completed" => r#"<path d="M3.5 8.5l3 3 6-6.5"/>"#,
        "failed" => r#"<path d="M4 4l8 8M12 4l-8 8"/>"#,
        "unknown" => r#"<path d="M4.5 8h7"/>"#,
        "cancelled" => r#"<circle cx="8" cy="8" r="5.5"/><path d="M4.5 11.5l7-7"/>"#,
        _ => r#"<circle cx="8" cy="8" r="5.5"/><path d="M8 5v3.2l2 1.3"/>"#,
    }
}

/// `body` at a reduced opacity.
fn calm(body: &str) -> String {
    format!(r#"<g opacity="{CALM}">{body}</g>"#)
}

/// A small icon node. A hotspot over the whole icon gives it a tooltip and, with `click`, a
/// click id.
fn small(body: &str, tip: &str, click: Option<&str>) -> Value {
    icon(wrap(body), SMALL, tip, click)
}

/// A drawing with an optional hotspot covering its full area. Decorative icons with neither a
/// click id nor a tooltip omit hotspots so they never intercept clicks on parent containers.
fn icon(source: String, (w, h): (u32, u32), tip: &str, click: Option<&str>) -> Value {
    let tip = crate::page::cut_chars(tip, 500);
    let mut node = json!({
        "type": "svg",
        "source": source,
        "width": w,
        "height": h,
        "alt": tip,
    });
    if click.is_some() || !tip.is_empty() {
        let mut spot = json!({"x": 0, "y": 0, "w": w, "h": h, "tooltip": tip});
        if let Some(id) = click {
            spot["id"] = json!(id);
        }
        node["hotspots"] = json!([spot]);
    }
    node
}

pub fn kind(kind: &str, tip: &str, click: Option<&str>) -> Value {
    small(&calm(kind_body(kind)), tip, click)
}

/// The status of a tool call or of an entry of the plan. Running items use Winc's native
/// 60fps ring spinner; finished items are softly faded.
pub fn status(status: &str, tip: &str, click: Option<&str>) -> Value {
    if status == "in_progress" {
        return json!({"type": "progress", "kind": "spinner"});
    }
    let body = status_body(status);
    if status == "completed" {
        small(&calm(body), tip, click)
    } else {
        small(body, tip, click)
    }
}

/// A ring filled to `percent` in the height of a button.
pub fn share(percent: u64, tip: &str) -> Value {
    let length = 2.0 * std::f64::consts::PI * 5.25;
    let filled = length * percent as f64 / 100.0;
    let body = format!(
        r#"<circle cx="8" cy="8" r="5.25" stroke-width="2" opacity="0.45"/><circle cx="8" cy="8" r="5.25" stroke-width="2" stroke-linecap="butt" stroke-dasharray="{filled:.2} {length:.2}" transform="rotate(-90 8 8)"/>"#
    );
    let source = wrap(&calm(&body)).replace("0 -2 16 20", "0 -6 16 28");
    icon(source, (16, 28), tip, None)
}

/// The status icon for a plan step: live spinner only while actively working, a calm target
/// ring-dot when paused on an in-progress step (never a frozen spinner), a checkmark when done,
/// and a clean open circle when pending.
pub fn plan_status(status: &str, active: bool, tip: &str) -> Value {
    match status {
        "in_progress" if active => json!({"type": "progress", "kind": "spinner"}),
        "in_progress" => small(
            r#"<circle cx="8" cy="8" r="5.25"/><circle cx="8" cy="8" r="2.1" fill="currentColor" stroke="none"/>"#,
            tip,
            None,
        ),
        "completed" => small(&calm(status_body("completed")), tip, None),
        "failed" | "cancelled" => small(status_body(status), tip, None),
        _ => small(&calm(r#"<circle cx="8" cy="8" r="5.25"/>"#), tip, None),
    }
}

/// The icon of an agent at the size of a line of text. A drawing made here fills the height of
/// the line, a downloaded icon is square.
pub fn agent_small(agent: &AgentInfo) -> Value {
    let file = agent_file(agent);
    let height = if file.is_some() { 16 } else { SMALL.1 };
    json!({
        "type": "svg",
        "source": file.unwrap_or_else(|| agent_drawing(agent)),
        "width": 16,
        "height": height,
        "alt": agent.name,
    })
}

/// The icon of the MCP servers beside those of [`agent_small`].
pub fn servers() -> Value {
    let body = r#"<rect x="2" y="2.5" width="12" height="4.5" rx="1"/><rect x="2" y="9" width="12" height="4.5" rx="1"/><path d="M4.75 4.75h.01M4.75 11.25h.01"/>"#;
    icon(wrap(body), SMALL, "", None)
}

/// The icon of a status that fills a line of text, with a text for screen readers.
pub fn mark(status: &str, alt: &str) -> Value {
    let (w, h) = SMALL;
    json!({
        "type": "svg",
        "source": wrap(status_body(status)),
        "width": w,
        "height": h,
        "alt": alt,
    })
}

/// The arrow of a row that shows or hides its details.
pub fn fold(open: bool) -> Value {
    let body = if open {
        r#"<path d="M4.5 6.5L8 10l3.5-3.5"/>"#
    } else {
        r#"<path d="M6.5 4.5L10 8l-3.5 3.5"/>"#
    };
    small(&calm(body), "", None)
}

/// A transparent node of `width` by `height` pixels.
pub fn spacer(width: u32, height: u32) -> Value {
    json!({
        "type": "svg",
        "source": format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"/>"#),
        "width": width,
        "height": height,
        "alt": "",
    })
}

/// The downloaded icon of an agent, when there is one.
fn agent_file(agent: &AgentInfo) -> Option<String> {
    (!is_custom(&agent.id) && agent.icon != FALLBACK_ICON)
        .then(|| fs::read_to_string(Path::new(&agent.icon)).ok())
        .flatten()
        .filter(|text| text.trim_start().starts_with("<svg"))
}

/// The drawing for an agent without a downloaded icon.
fn agent_drawing(agent: &AgentInfo) -> String {
    if is_custom(&agent.id) {
        wrap(r#"<path d="m5 4-4 4 4 4m6-8 4 4-4 4"/>"#)
    } else {
        wrap(CHIP)
    }
}

/// The icon source of an agent. Registry icons use `currentColor`.
fn agent_source(agent: &AgentInfo) -> String {
    agent_file(agent).unwrap_or_else(|| agent_drawing(agent))
}

/// The source with every `currentColor` replaced by `colour`.
fn tinted(source: &str, colour: &str) -> String {
    const NAME: &str = "currentcolor";
    let lower = source.to_ascii_lowercase();
    let mut out = String::with_capacity(source.len());
    let mut from = 0;
    for (at, _) in lower.match_indices(NAME) {
        out.push_str(&source[from..at]);
        out.push_str(colour);
        from = at + NAME.len();
    }
    out.push_str(&source[from..]);
    out
}

/// The source with the content of the root element wrapped in a group of low opacity.
fn faded(source: &str) -> String {
    let wrapped = || {
        let start = source.find("<svg")?;
        let mut quote = None;
        let mut end = None;
        for (at, c) in source[start..].char_indices() {
            match (quote, c) {
                (None, '"' | '\'') => quote = Some(c),
                (Some(open), _) if open == c => quote = None,
                (None, '>') => {
                    end = Some(start + at);
                    break;
                }
                _ => {}
            }
        }
        let end = end.filter(|end| !source[..*end].ends_with('/'))?;
        let close = source.rfind("</svg>").filter(|close| *close > end)?;
        Some(format!(
            "{}<g opacity=\"{FADE}\">{}</g>{}",
            &source[..=end],
            &source[end + 1..close],
            &source[close..]
        ))
    };
    wrapped().unwrap_or_else(|| source.to_owned())
}

/// The large, faded icon in the colour of the agent that fills the empty chat.
pub fn background(agent: &AgentInfo) -> Value {
    let colour = BRANDS
        .iter()
        .find(|(id, _)| *id == agent.id)
        .map_or(NEUTRAL, |(_, colour)| *colour);
    json!({
        "type": "svg",
        "source": faded(&tinted(&agent_source(agent), colour)),
        "width": BACKGROUND,
        "height": BACKGROUND,
        "alt": agent.name,
    })
}
