//! The view of the MCP servers.

use super::tools::status_name;
use super::views::view;
use super::*;
use crate::mcp::{self, Check, Server};

/// The most names of tools shown for a server.
const MAX_TOOLS: usize = 100;
/// Where the names of the servers start: after the icon and the gap of a row.
const NAME_INSET: u32 = 32;

pub(super) fn server_nodes(ctx: &Ctx, state: &State) -> Value {
    view(ctx, state, vec![servers_node(ctx, state)])
}

/// The status of a server, named like that of a tool call, and the dim text behind its name.
fn standing(ctx: &Ctx, state: &State, server: &Server) -> (Option<&'static str>, String) {
    if state.memory.mcp_off_for_all(&server.name) {
        return (None, String::new());
    }
    if state.phase == Phase::Ready && !server.suits(&state.caps) {
        let agent = agents::find(&state.agents, &state.provider);
        let text = ctx.format(MCP_UNSUITED, &[("agent", &agent.name)]);
        return (Some("cancelled"), text);
    }
    match mcp::check_of(state, server) {
        Some(Check::Running) => (Some("in_progress"), String::new()),
        Some(Check::Works(tools)) => {
            let count = tools.len().to_string();
            (
                Some("completed"),
                ctx.format(MCP_TOOLS, &[("count", &count)]),
            )
        }
        Some(Check::Failed(_)) => (Some("failed"), String::new()),
        None => (None, String::new()),
    }
}

/// A row that ends with a switch below the last button of the heading.
fn switch_row(row: Value, id: String, on: bool, name: &str) -> Value {
    json!({"type": "box", "direction": "row", "gap": 0, "children": [
        row,
        {"type": "checkbox", "id": id, "value": on, "tooltip": cut_chars(name, MAX_TOOLTIP)},
    ]})
}

/// What the open row of a server shows below it: its command or address, the result of the check
/// and a switch for each agent that the user has connected.
fn details(ctx: &Ctx, state: &State, at: usize, server: &Server) -> Value {
    let mut rows = Vec::new();
    if server.name == crate::folder_server::NAME {
        rows.push(muted(ctx.tr(MCP_FOLDER_SERVER)));
    } else {
        let mut line = mono(&server.line());
        line["muted"] = json!(true);
        rows.push(line);
    }
    match mcp::check_of(state, server) {
        Some(Check::Failed(error)) => {
            let error = span(cut(&error, MAX_TOOL_TEXT), Some("ansi:red"));
            rows.push(json!({"type": "text", "spans": [error]}));
        }
        Some(Check::Works(tools)) if !tools.is_empty() => {
            rows.push(muted(tools[..tools.len().min(MAX_TOOLS)].join(", ")));
        }
        _ => {}
    }
    if !state.memory.mcp_off_for_all(&server.name) {
        let used = state.agents.iter().enumerate();
        let used = used.filter(|(_, agent)| picker::used(state, agent) || state.chosen(&agent.id));
        let switches: Vec<Value> = used
            .map(|(index, agent)| {
                let row = json!({"type": "box", "direction": "row", "gap": 8, "children": [
                    icons::agent_small(agent),
                    {"type": "text", "text": agent.name},
                ]});
                let on = state.memory.mcp_on(&server.name, &agent.id);
                switch_row(row, format!("mcpa:{at}:{index}"), on, &agent.name)
            })
            .collect();
        rows.push(json!({"type": "box", "gap": 0, "children": switches}));
    }
    inset(
        NAME_INSET,
        json!({"type": "box", "gap": 6, "children": rows}),
    )
}

fn server_row(ctx: &Ctx, state: &State, at: usize, server: &Server) -> Value {
    let (status, note) = standing(ctx, state, server);
    let name = cut_line(&server.name, NAME_WIDTH);
    let on = !state.memory.mcp_off_for_all(&server.name);
    let mut spans = vec![match status {
        Some("failed") => span(name, Some("ansi:red")),
        _ if !on => json!({"text": name, "dim": true}),
        _ => span(name, None),
    }];
    if !note.is_empty() {
        spans.push(json!({"text": format!("  {note}"), "dim": true}));
    }
    let sign = match status {
        Some(status) => icons::status(status, &status_name(ctx, status), None),
        None => icons::spacer(16, 20),
    };
    let row = json!({
        "type": "box",
        "id": format!("mcpr:{at}"),
        "click": true,
        "direction": "row",
        "gap": 8,
        "children": [sign, {"type": "text", "spans": spans}],
    });
    switch_row(row, format!("mcps:{at}"), on, &server.name)
}

/// The heading with the buttons, the note about a session with other servers, and the list.
pub(super) fn servers_node(ctx: &Ctx, state: &State) -> Value {
    let (list, error) = mcp::listed(ctx, state.workspace.as_ref());
    let mut children = vec![json!({
        "type": "box", "direction": "row", "gap": 4, "children": [
            icon_button("mcp", ctx.tr(UI_BACK_TO_CHAT), BACK_ICON, false),
            {"type": "box", "children": [bold(ctx.tr(MCP_SERVERS))]},
            icon_button("mcpcheck", ctx.tr(MCP_CHECK), "winc:refresh", false),
            icon_button("mcpedit", ctx.tr(MCP_EDIT), "winc:configure", false),
        ],
    })];
    if mcp::outdated(ctx, state) {
        children.push(json!({
            "type": "box", "direction": "row", "gap": 6, "children": [
                inset(NAME_INSET, muted(ctx.tr(MCP_OUTDATED))),
                disabled(
                    button("mcpconnect".to_owned(), ctx.tr(UI_RECONNECT), false),
                    state.working(),
                ),
            ],
        }));
    }
    if let Some(error) = error {
        children.push(tone("error", cut(&error, MAX_TOOL_TEXT)));
    }
    let remote = (state.workspace.as_ref()).is_some_and(|place| place.host.is_some());
    if remote {
        let text = format!("{}  {}", crate::folder_server::NAME, ctx.tr(MCP_LOCAL_ONLY));
        children.push(json!({
            "type": "box",
            "style": "flush",
            "direction": "row",
            "gap": 8,
            "children": [icons::spacer(16, 20), {"type": "text", "spans": [{"text": text, "dim": true}]}],
        }));
    }
    for (at, server) in list.iter().enumerate() {
        children.push(server_row(ctx, state, at, server));
        if state.mcp_shown.as_ref() == Some(&server.name) {
            children.push(details(ctx, state, at, server));
        }
    }
    if list.is_empty() && !remote {
        children.push(inset(NAME_INSET, muted(ctx.tr(MCP_NONE))));
    }
    json!({"type": "box", "id": SERVERS, "grow": true, "gap": 2, "children": children})
}
