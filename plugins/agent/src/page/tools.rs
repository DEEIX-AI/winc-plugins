//! Tool calls: the compact row with its details and the card of a permission request.

use super::*;
use crate::acp::PermissionOption;
use crate::diffstat::{diff_lines, line_stats};

/// The changed files of a tool call that are listed.
const MAX_DIFFS: usize = 5;

/// The last `count` lines of `text`, without the blank lines at its end.
fn last_lines(text: &str, count: usize) -> &str {
    let text = text.trim_end();
    let start = text
        .rmatch_indices('\n')
        .nth(count.saturating_sub(1))
        .map_or(0, |(at, _)| at + 1);
    &text[start..]
}

/// The end of the output in a crisp subtle code block. A first line of three dots stands for
/// omitted lines.
fn output_node(state: &State, text: &str) -> Value {
    let whole = text.trim_end();
    let tail = relative(state, last_lines(text, TAIL_LINES));
    let start = tail.ceil_char_boundary(tail.len().saturating_sub(MAX_TOOL_TEXT));
    let more = relative(state, whole).len() > tail.len() - start;
    let dots = if more { "…\n" } else { "" };
    json!({
        "type": "code",
        "text": format!("{dots}{}", &tail[start..]),
    })
}

/// The text without the code fence around it.
fn unfenced(text: &str) -> &str {
    let fence = |line: &str| line.len() >= 3 && line.chars().all(|c| c == '`');
    match text.trim().split_once('\n') {
        Some((first, rest)) if first.starts_with("```") => match rest.rsplit_once('\n') {
            Some((body, last)) if fence(last.trim()) => body,
            None if fence(rest.trim()) => "",
            _ => text,
        },
        _ => text,
    }
}

/// The text a tool call reports, each part as `read` returns it.
fn tool_text(tool: &Tool, read: fn(&str) -> &str) -> String {
    tool.content
        .iter()
        .filter_map(|content| match content {
            Content::Text(text) => Some(read(text)),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The command lines of a tool call that `title` does not contain.
fn commands<'a>(state: &'a State, tool: &'a Tool, title: &str) -> Vec<&'a str> {
    let terminals = tool.content.iter().filter_map(|content| match content {
        Content::Terminal(id) => state.terminals.iter().find(|term| term.id == *id),
        _ => None,
    });
    let mut lines: Vec<&str> = Vec::new();
    for line in (tool.command.as_deref().into_iter()).chain(terminals.map(|t| t.command.as_str())) {
        if !title.contains(line) && !lines.contains(&line) {
            lines.push(line);
        }
    }
    lines
}

/// The command line that a tool call runs.
pub fn command_of<'a>(state: &'a State, tool: &'a Tool) -> Option<&'a str> {
    commands(state, tool, "").into_iter().next()
}

/// Whether the title of a tool call is a command line.
fn says_command(state: &State, tool: &Tool) -> bool {
    tool.kind == "execute" && commands(state, tool, &tool.title).is_empty()
}

/// A command line in a clean shell code block, optionally with a trailing paste-to-terminal button.
fn command_node(line: &str, paste: Option<(String, String)>) -> Value {
    let mut node = json!({
        "type": "code",
        "language": "sh",
        "text": cut_chars(line, MAX_NODE_TEXT),
    });
    if let Some((id, tip)) = paste {
        node["action"] = json!({
            "id": id,
            "icon": "winc:terminal",
            "tooltip": cut_chars(&tip, MAX_TOOLTIP),
        });
    }
    node
}

/// Whether `title` names the only file that a tool call changes.
fn names_the_file(state: &State, tool: &Tool, title: &str) -> bool {
    let mut paths = tool.content.iter().filter_map(|content| match content {
        Content::Diff { path, .. } => Some(relative(state, path)),
        _ => None,
    });
    paths.next().is_some_and(|path| title.contains(&path)) && paths.next().is_none()
}

/// A row for each changed file: its path, its line counts and the button that opens the diff.
/// While the details are open, the changed lines follow their file. A file that `named` says
/// the title names keeps only the button.
fn diff_nodes(state: &State, tool: &Tool, at: usize, label: &str, named: bool) -> Vec<Value> {
    let diffs: Vec<(&str, &str, &str)> = tool
        .content
        .iter()
        .filter_map(|content| match content {
            Content::Diff { path, old, new } => Some((
                path.as_str(),
                old.as_deref().unwrap_or_default(),
                new.as_str(),
            )),
            _ => None,
        })
        .collect();
    let mut nodes = Vec::new();
    for (n, (path, old, new)) in diffs.iter().take(MAX_DIFFS).enumerate() {
        let shown = relative(state, path);
        if !named {
            let (added, removed) = line_stats(old, new);
            let mut spans = vec![span(shown.as_str(), None)];
            spans.extend(count_spans(added, removed));
            nodes.push(file_row(vec![
                json!({"type": "text", "spans": spans}),
                compact(
                    format!("tdiff:{at}:{n}"),
                    label.to_owned(),
                    "winc:diff",
                    &shown,
                ),
            ]));
        }
        if tool.open
            && let Some(code) = diff_code_node(old, new)
        {
            nodes.push(code);
        }
    }
    if named {
        let mut open = button(format!("tdiff:{at}:0"), label.to_owned(), false);
        open["icon"] = json!("winc:diff");
        nodes.push(open);
    }
    nodes
}

/// The line that says how many diffs of a tool call are not shown.
fn more_diffs(ctx: &Ctx, tool: &Tool) -> Option<Value> {
    let count = tool
        .content
        .iter()
        .filter(|content| matches!(content, Content::Diff { .. }))
        .count();
    (count > MAX_DIFFS).then(|| {
        let more = (count - MAX_DIFFS).to_string();
        muted(ctx.format(UI_MORE_DIFFS, &[("count", &more)]))
    })
}

/// The changed lines of one diff in diff syntax.
fn diff_code_node(old: &str, new: &str) -> Option<Value> {
    let text = diff_lines(old, new, MAX_NODE_TEXT);
    (!text.is_empty()).then(|| {
        json!({
            "type": "code",
            "language": "diff",
            "text": text,
        })
    })
}

/// The nodes shown when the details of a tool call are open: what the row does not say.
/// `short` is the title as the row shows it.
fn tool_details(
    ctx: &Ctx,
    state: &State,
    (at, tool): (usize, &Tool),
    (title, short): (&str, &str),
) -> Vec<Value> {
    let mut children = Vec::new();
    let mut shown_commands: Vec<String> = Vec::new();
    let paste_id = format!("tpaste:{at}");
    let paste_tip = ctx.tr(UI_PASTE_COMMAND);
    let mut paste_attached = false;
    let take_paste = |attached: &mut bool| {
        if *attached {
            None
        } else {
            *attached = true;
            Some((paste_id.clone(), paste_tip.clone()))
        }
    };
    if short != title {
        if says_command(state, tool) {
            shown_commands.push(title.trim().to_owned());
            children.push(command_node(title, take_paste(&mut paste_attached)));
        } else {
            children.push(mono(title));
        }
    }
    for command in commands(state, tool, &tool.title) {
        let rel = relative(state, command);
        if !shown_commands.iter().any(|seen| seen == rel.trim()) {
            shown_commands.push(rel.trim().to_owned());
            children.push(command_node(&rel, take_paste(&mut paste_attached)));
        }
    }
    let text = tool_text(tool, unfenced);
    if !text.trim().is_empty() {
        children.push(output_node(state, &text));
    }
    for content in &tool.content {
        if let Content::Terminal(id) = content
            && let Some(term) = state.terminals.iter().find(|term| term.id == *id)
            && !term.tail.trim().is_empty()
            && term.tail.trim() != text.trim()
        {
            children.push(output_node(state, &term.tail));
        }
    }
    if !paste_attached && let Some(command) = command_of(state, tool) {
        let rel = relative(state, command);
        children.push(command_node(&rel, take_paste(&mut paste_attached)));
    }
    let named = names_the_file(state, tool, title);
    children.extend(diff_nodes(state, tool, at, &ctx.tr(UI_DIFF), named));
    children.extend(more_diffs(ctx, tool));
    children
}

/// What the agent wants to do, from the kind of the tool call.
fn action_text(ctx: &Ctx, tool: &Tool) -> String {
    ctx.tr(match tool.kind.as_str() {
        "edit" => PERM_EDIT,
        "delete" => PERM_DELETE,
        "move" => PERM_MOVE,
        "read" => PERM_READ,
        "search" => PERM_SEARCH,
        "execute" => PERM_EXECUTE,
        "fetch" => PERM_FETCH,
        _ => PERM_OTHER,
    })
}

/// Whether an option label looks like a numbered choice (e.g. `"1. ..."` or `"2、..."`).
fn looks_numbered(label: &str) -> bool {
    let trimmed = label.trim_start();
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0
        && trimmed[digits..]
            .chars()
            .next()
            .is_some_and(|c| matches!(c, '.' | ')' | '、' | ':'))
}

/// The answers to a permission request: standard 2-3 short choices render as a single clean button
/// row; longer, numbered, or multi-choice prompts render uniformly as ordered clickable list rows
/// so buttons and rows never mix or scramble order.
fn permission_buttons(ctx: &Ctx, at: usize, options: &[PermissionOption], named: bool) -> Value {
    let long = |label: &str| cut_columns(label, OPTION_WIDTH) != label;
    let clicks = winc::supports(&ctx.host, winc::REV_CLICK);
    let first = |kind: &str| options.iter().position(|option| option.kind == kind);
    let (once, deny) = (first("allow_once"), first("reject_once"));
    let numbered = options.iter().any(|o| looks_numbered(&o.name));
    let any_long = options.iter().any(|o| long(&o.name));
    let listed = clicks && (any_long || numbered || options.len() > 3);
    if listed {
        let rows: Vec<Value> = options
            .iter()
            .enumerate()
            .map(|(index, option)| {
                let id = format!("perm:{at}:{index}");
                let mut children = Vec::new();
                if !numbered && option.kind.starts_with("reject") {
                    children.push(icons::mark("failed", ""));
                }
                children.push(json!({"type": "text", "text": cut(&option.name, MAX_TEXT)}));
                json!({
                    "type": "box",
                    "id": id,
                    "style": "flush",
                    "click": true,
                    "activate": true,
                    "direction": "row",
                    "gap": 6,
                    "children": children,
                })
            })
            .collect();
        return json!({"type": "box", "gap": 2, "children": rows});
    }
    let main = once.into_iter().chain(deny);
    let others = (0..options.len()).filter(|index| ![once, deny].contains(&Some(*index)));
    let buttons: Vec<Value> = main
        .chain(others)
        .map(|index| {
            let option = &options[index];
            let id = format!("perm:{at}:{index}");
            let primary = once == Some(index);
            let label = if named {
                option.name.clone()
            } else if primary {
                ctx.tr(PERM_ONCE)
            } else if deny == Some(index) {
                ctx.tr(PERM_DENY)
            } else {
                option.name.clone()
            };
            let mut node = if !named && deny == Some(index) {
                subtle_button(id, label)
            } else {
                button(id, label, primary)
            };
            node["tooltip"] = json!(cut_chars(&option.name, MAX_TOOLTIP));
            node
        })
        .collect();
    json!({"type": "box", "direction": "row", "gap": 8, "children": buttons})
}

/// The card that asks the user to allow what the agent wants to do. It shows the title and the
/// command of the tool call as the agent sent them, and its raw input when nothing else
/// describes it. A change of the mode asks with its title and the names of its options.
fn permission_card(
    ctx: &Ctx,
    state: &State,
    (at, tool): (usize, &Tool),
    options: &[PermissionOption],
) -> Value {
    let title = tool.title.trim();
    let named = tool.kind == "switch_mode" && !title.is_empty();
    let heading = bold(if named {
        cut(title, MAX_TEXT)
    } else {
        let name = match tool.owner {
            Some(at) => {
                let name = subagent_name(ctx, &state.subagents[at]);
                format!("“{}”", cut_line(&name, TOOL_WIDTH))
            }
            None => agents::find(&state.agents, &state.provider).name.clone(),
        };
        let action = action_text(ctx, tool);
        ctx.format(PERM_TITLE, &[("agent", &name), ("action", &action)])
    });
    let mut children = vec![heading];
    let only_names_file = tool.kind == "edit"
        && title.split_whitespace().count() <= 2
        && names_the_file(state, tool, &relative(state, title));
    if !named && !title.is_empty() && !only_names_file {
        children.push(if says_command(state, tool) {
            command_node(title, None)
        } else {
            json!({"type": "markdown", "source": cut(title, MAX_TEXT)})
        });
    }
    let mut details: Vec<Value> = commands(state, tool, title)
        .into_iter()
        .map(|cmd| command_node(cmd, None))
        .collect();
    let scrolling = |node: Value| {
        json!({
            "type": "box",
            "id": format!("request{at}"),
            "maxHeight": REQUEST_HEIGHT,
            "children": [node],
        })
    };
    let text = tool_text(tool, |text| text);
    if !text.trim().is_empty() {
        let source = cut(&text, MAX_REPLY);
        details.push(scrolling(json!({"type": "markdown", "source": source})));
    }
    details.extend(diff_nodes(state, tool, at, &ctx.tr(UI_PREVIEW), false));
    details.extend(more_diffs(ctx, tool));
    if let (true, None, Some(input)) = (details.is_empty(), &tool.command, &tool.input) {
        let code = scrolling(json!({
            "type": "code",
            "language": "json",
            "text": cut_chars(input, MAX_NODE_TEXT),
        }));
        if !title.is_empty() {
            details.push(json!({
                "type": "tabs",
                "kind": "disclosure",
                "id": format!("reqraw{at}"),
                "titles": [ctx.tr(UI_SHOW_DETAILS)],
                "selected": null,
                "children": [code],
            }));
        } else {
            details.push(code);
        }
    }
    children.extend(details);
    children.extend(tool_images(ctx, state, tool));
    children.push(permission_buttons(ctx, at, options, named));
    json!({
        "type": "box",
        "id": format!("tool{at}"),
        "style": "card",
        "gap": 8,
        "children": children,
    })
}

/// The name of the status of a tool call or of an entry of the plan.
pub(super) fn status_name(ctx: &Ctx, status: &str) -> String {
    ctx.tr(match status {
        "in_progress" => TOOL_RUNNING,
        "completed" => TOOL_DONE,
        "failed" => TOOL_FAILED,
        "cancelled" => TOOL_CANCELLED,
        "unknown" => TOOL_UNKNOWN,
        _ => TOOL_PENDING,
    })
}

/// The row of a tool call, flush with the unified timeline icon/text axis (0 / 8 / 22).
pub(super) fn tool_row(id: Option<&str>, children: Vec<Value>) -> Value {
    let mut row = json!({
        "type": "box",
        "style": "flush",
        "direction": "row",
        "gap": 6,
        "children": children,
    });
    if let Some(id) = id {
        row["id"] = json!(id);
        row["click"] = json!(true);
        row["activate"] = json!(true);
    }
    row
}

/// The title of a tool call, with its target when the title is a single word.
fn tool_title(tool: &Tool) -> String {
    if tool.title.is_empty() {
        tool.id.clone()
    } else if !tool.title.contains([' ', '/', '\\', ':'])
        && let Some(target) = tool.target.as_deref()
    {
        format!("{} {target}", tool.title)
    } else {
        tool.title.clone()
    }
}

/// The title of a tool call as muted text in one line.
pub(super) fn step_node(state: &State, tool: &Tool) -> Value {
    let title = relative(state, &tool_title(tool));
    if says_command(state, tool) {
        json!({"type": "text", "muted": true, "mono": true, "text": cut_line(&title, COMMAND_WIDTH)})
    } else {
        json!({"type": "text", "muted": true, "text": short_name(&title, TOOL_WIDTH)})
    }
}

pub(super) fn tool_node(ctx: &Ctx, state: &State, at: usize, tool: &Tool) -> Value {
    if let Some(prompt) = &tool.prompt {
        return permission_card(ctx, state, (at, tool), &prompt.options);
    }
    let raw_title = tool_title(tool);
    let title = relative(state, &raw_title);
    let (mut added, mut removed) = (0, 0);
    for content in &tool.content {
        if let Content::Diff { old, new, .. } = content {
            let (more, less) = line_stats(old.as_deref().unwrap_or_default(), new);
            added += more;
            removed += less;
        }
    }
    let counts = count_spans(added, removed);
    let taken: usize = counts
        .iter()
        .map(|span| span["text"].as_str().or(span.as_str()).map_or(0, str::len))
        .sum();
    // A title that says the command line looks like one and is cut at its end.
    let is_command = says_command(state, tool);
    let short = if is_command {
        cut_line(&title, COMMAND_WIDTH)
    } else {
        short_name(&title, TOOL_WIDTH.saturating_sub(taken))
    };
    let details = tool_details(ctx, state, (at, tool), (&title, &short));
    let toggle = format!("tt:{at}");
    let click = (!details.is_empty()).then_some(toggle.as_str());
    let tip = cut_chars(&title, MAX_TOOLTIP);
    let title_span = match tool.status.as_str() {
        "failed" => span(short, Some("ansi:red")),
        "completed" => json!({"text": short, "dim": true}),
        _ => span(short, None),
    };
    let mut spans = vec![title_span];
    spans.extend(counts);
    let mut text = json!({"type": "text", "spans": spans});
    if is_command {
        text["mono"] = json!(true);
    }
    let icon_kind = if tool.kind == "other" || tool.kind.is_empty() {
        let lower = raw_title.trim_start().to_ascii_lowercase();
        if lower.starts_with("subagent")
            || lower.starts_with("spawn_subagent")
            || lower.starts_with("agent_spawn")
        {
            "subagent"
        } else {
            tool.kind.as_str()
        }
    } else {
        tool.kind.as_str()
    };
    let mut parts = vec![
        icons::kind(icon_kind, &tip, click),
        text,
        icons::status(&tool.status, &status_name(ctx, &tool.status), click),
    ];
    parts.extend(click.map(|_| icons::fold(tool.open)));
    let mut children = vec![tool_row(click, parts)];
    let pics = tool_images(ctx, state, tool);
    if !pics.is_empty() {
        children.push(json!({
            "type": "box",
            "style": "rail",
            "gap": 6,
            "children": pics,
        }));
    }
    if !details.is_empty() {
        children.push(json!({
            "type": "box",
            "id": format!("td:{at}"),
            "style": "rail",
            "open": tool.open,
            "gap": 6,
            "children": details,
        }));
    }
    json!({
        "type": "box",
        "id": format!("tool{at}"),
        "gap": 2,
        "children": children,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_code_and_tooltip_stay_within_strict_update_limits() {
        let long_cmd = "echo 非常长的命令 ".repeat(1000);
        let long_tip = "提示".repeat(400);
        let node = command_node(&long_cmd, Some(("tpaste:0".to_owned(), long_tip)));
        let text = node["text"].as_str().unwrap();
        let tip = node["action"]["tooltip"].as_str().unwrap();
        assert_eq!(text.chars().count(), MAX_NODE_TEXT);
        assert!(text.ends_with('…'));
        assert_eq!(tip.chars().count(), MAX_TOOLTIP);
        assert!(tip.ends_with('…'));
    }

    #[test]
    fn an_edit_diff_is_shown_in_diff_syntax() {
        let node = diff_code_node("let x = 1;", "let x = 2;").unwrap();
        assert_eq!(node["type"].as_str(), Some("code"));
        assert_eq!(node["language"].as_str(), Some("diff"));
        assert_eq!(node["text"].as_str(), Some("-let x = 1;\n+let x = 2;\n"));
        assert!(diff_code_node("same", "same").is_none());
    }

    #[test]
    fn a_write_diff_shows_its_added_lines() {
        let state = State::new();
        let tool = Tool {
            id: "w1".into(),
            owner: None,
            title: "Write `/w/a.rs`".into(),
            status: "completed".into(),
            content: vec![Content::Diff {
                path: "/w/a.rs".into(),
                old: None,
                new: "a\nb".into(),
            }],
            pics: Vec::new(),
            prompt: None,
            kind: "edit".into(),
            open: true,
            recorded: true,
            before: Default::default(),
            input: None,
            command: None,
            target: None,
        };
        let named = names_the_file(&state, &tool, &tool.title);
        let nodes = diff_nodes(&state, &tool, 0, "Diff", named);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0]["type"].as_str(), Some("code"));
        assert_eq!(nodes[0]["language"].as_str(), Some("diff"));
        assert_eq!(nodes[0]["text"].as_str(), Some("+a\n+b\n"));
        assert_eq!(nodes[1]["type"].as_str(), Some("button"));
    }

    #[test]
    fn diffs_of_several_files_are_each_shown_under_their_path() {
        let state = State::new();
        let tool = Tool {
            id: "m1".into(),
            owner: None,
            title: "Edit files".into(),
            status: "completed".into(),
            content: vec![
                Content::Diff {
                    path: "/w/a.rs".into(),
                    old: Some("a".into()),
                    new: "b".into(),
                },
                Content::Diff {
                    path: "/w/b.rs".into(),
                    old: None,
                    new: "c".into(),
                },
            ],
            pics: Vec::new(),
            prompt: None,
            kind: "edit".into(),
            open: true,
            recorded: true,
            before: Default::default(),
            input: None,
            command: None,
            target: None,
        };
        let named = names_the_file(&state, &tool, &tool.title);
        let nodes = diff_nodes(&state, &tool, 0, "Diff", named);
        assert_eq!(nodes.len(), 4);
        assert_eq!(
            nodes[0]["children"][0]["spans"][0].as_str(),
            Some("/w/a.rs")
        );
        assert_eq!(nodes[1]["language"].as_str(), Some("diff"));
        assert_eq!(nodes[1]["text"].as_str(), Some("-a\n+b\n"));
        assert_eq!(
            nodes[2]["children"][0]["spans"][0].as_str(),
            Some("/w/b.rs")
        );
        assert_eq!(nodes[3]["text"].as_str(), Some("+c\n"));
    }

    #[test]
    fn a_closed_tool_does_not_build_its_diff_lines() {
        let state = State::new();
        let tool = Tool {
            id: "w2".into(),
            owner: None,
            title: "Write `/w/a.rs`".into(),
            status: "completed".into(),
            content: vec![Content::Diff {
                path: "/w/a.rs".into(),
                old: None,
                new: "a".into(),
            }],
            pics: Vec::new(),
            prompt: None,
            kind: "edit".into(),
            open: false,
            recorded: true,
            before: Default::default(),
            input: None,
            command: None,
            target: None,
        };
        let named = names_the_file(&state, &tool, &tool.title);
        let nodes = diff_nodes(&state, &tool, 0, "Diff", named);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0]["type"].as_str(), Some("button"));
    }
}
