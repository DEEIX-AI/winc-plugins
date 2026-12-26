//! Reads INI, Java properties and `.env` files into a [`Node`]. All values are texts.

use crate::read::{Places, Problem, Read, grouped};
use crate::value::{Kind, Node};
use std::collections::HashMap;

type Members = Vec<(String, Node)>;

fn fail<T>(key: &'static str, at: (u32, u32)) -> Read<T> {
    Err(Problem {
        key,
        detail: String::new(),
        at,
    })
}

fn object(members: Members) -> Read<Node> {
    if members.is_empty() {
        return fail("empty", (1, 1));
    }
    Ok(Node {
        kind: Kind::Map(members),
        at: (1, 1),
    })
}

/// Reads keys and sections. A key that a section repeats has a list of its values.
pub fn ini(text: &str) -> Read<Node> {
    let mut sections: Vec<(String, (u32, u32), Members)> = Vec::new();
    let mut index = HashMap::new();
    let mut members = Members::new();
    // The indent of the last key, whose value goes on in the lines that are indented more.
    let mut last = None;
    let mut open: Option<usize> = None;
    let mut joined = false;
    let mut blank = 0;
    for (number, row) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = row.trim();
        let indent = row.len() - row.trim_start().len();
        let at = (number as u32 + 1, indent as u32 + 1);
        let members = match open {
            Some(i) => &mut sections[i].2,
            None => &mut members,
        };
        if line.is_empty() {
            joined = false;
            blank += 1;
            continue;
        }
        let more = joined || last.is_some_and(|last| indent > last);
        if line.starts_with('#') || !joined && line.starts_with(';') {
            continue;
        }
        let blank = std::mem::take(&mut blank);
        if more
            && let Some((_, node)) = members.last_mut()
            && let Kind::Text(value) = &mut node.kind
        {
            if !value.is_empty() {
                value.push_str(&if joined {
                    " ".into()
                } else {
                    "\n".repeat(blank + 1)
                });
            }
            joined = extend(value, line);
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let close = rest.match_indices(']').map(|(i, _)| i).find(|i| {
                let after = rest[i + 1..].trim_start();
                after.is_empty() || after.starts_with([';', '#'])
            });
            let Some(close) = close else {
                return fail("problem.section", at);
            };
            let name = rest[..close].trim().to_owned();
            let next = sections.len();
            let i = *index.entry(name.clone()).or_insert(next);
            if i == next {
                sections.push((name, at, Members::new()));
            }
            (open, last) = (Some(i), None);
            continue;
        }
        let (key, kind) = match separator(line) {
            Some(i) => {
                let mut value = String::new();
                joined = extend(&mut value, line[i + 1..].trim_start());
                (line[..i].trim_end(), Kind::Text(value))
            }
            None if line.contains(char::is_whitespace) => return fail("problem.equals", at),
            None => (line, Kind::Null),
        };
        if key.is_empty() {
            return fail("problem.key", at);
        }
        last = Some(indent);
        members.push((key.to_owned(), Node { kind, at }));
    }
    let bare = |members: Members| {
        let mut members = grouped(members);
        for (_, node) in &mut members {
            unquote(node);
        }
        members
    };
    members = bare(members);
    for (name, at, inner) in sections {
        let kind = Kind::Map(bare(inner));
        members.push((name, Node { kind, at }));
    }
    object(grouped(members))
}

/// Adds `line` to `value`. Returns whether a backslash continues it in the next line, which one at
/// the end of a path does not.
fn extend(value: &mut String, line: &str) -> bool {
    let rest = line.strip_suffix('\\');
    let rest =
        rest.filter(|rest| rest.is_empty() || rest.ends_with([' ', '\t', ';', '&', '|', '{']));
    value.push_str(rest.unwrap_or(line).trim_end());
    rest.is_some()
}

/// Where the key of `line` ends. A colon counts before a space, or without an equals sign.
fn separator(line: &str) -> Option<usize> {
    let ends = ["=", ": ", ":\t"].iter().filter_map(|end| line.find(end));
    ends.min().or(line.find(':'))
}

/// Removes the quotes around the texts of `node`.
fn unquote(node: &mut Node) {
    match &mut node.kind {
        Kind::List(items) => items.iter_mut().for_each(unquote),
        Kind::Text(text) => {
            let inner = ['"', '\''].into_iter().find_map(|quote| {
                let inner = text.strip_prefix(quote)?.strip_suffix(quote)?;
                (!inner.contains(quote)).then(|| inner.to_owned())
            });
            if let Some(inner) = inner {
                *text = inner;
            }
        }
        _ => {}
    }
}

/// The white space of a properties file.
const SPACE: [char; 3] = [' ', '\t', '\u{c}'];

/// Reads a Java properties file.
pub fn properties(text: &str) -> Read<Node> {
    let mut members = Members::new();
    let mut rows = text.trim_start_matches('\u{feff}').lines().zip(1..);
    while let Some((row, number)) = rows.next() {
        let line = row.trim_start_matches(SPACE);
        let at = (number, (row.len() - line.len()) as u32 + 1);
        if line.is_empty() || line.starts_with(['#', '!']) {
            continue;
        }
        let mut line = line.to_owned();
        while (line.len() - line.trim_end_matches('\\').len()) % 2 == 1 {
            line.pop();
            match rows.next() {
                Some((next, _)) => line += next.trim_start_matches(SPACE),
                None => break,
            }
        }
        let mut escaped = false;
        let end = line.find(|c: char| {
            let found = !escaped && (SPACE.contains(&c) || c == '=' || c == ':');
            escaped = c == '\\' && !escaped;
            found
        });
        let (key, rest) = line.split_at(end.unwrap_or(line.len()));
        let rest = rest.trim_start_matches(SPACE);
        let value = rest.strip_prefix(['=', ':']).unwrap_or(rest);
        let value = value.trim_start_matches(SPACE);
        let (Some(key), Some(value)) = (unescape(key), unescape(value)) else {
            return fail("problem.escape", at);
        };
        let kind = Kind::Text(value);
        members.push((key, Node { kind, at }));
    }
    object(members)
}

/// `text` without the escapes of a properties file, or `None` when one lacks its digits.
fn unescape(text: &str) -> Option<String> {
    let mut units = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let c = match (c, if c == '\\' { chars.next() } else { None }) {
            (_, Some('u')) => {
                let digits = chars.as_str().get(..4)?;
                units.push(u16::from_str_radix(digits, 16).ok()?);
                chars = chars.as_str()[4..].chars();
                continue;
            }
            (_, Some('n')) => '\n',
            (_, Some('t')) => '\t',
            (_, Some('r')) => '\r',
            (_, Some('f')) => '\u{c}',
            (_, Some(escaped)) => escaped,
            (c, None) => c,
        };
        units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    Some(String::from_utf16_lossy(&units))
}

/// Reads the variables of a `.env` file. A quoted value may have several lines.
pub fn dotenv(text: &str) -> Read<Node> {
    let places = Places::new(text);
    let mut members = Members::new();
    let mut next = 0;
    while next < text.len() {
        let start = next;
        next = text[start..]
            .find('\n')
            .map_or(text.len(), |i| start + i + 1);
        let row = &text[start..next];
        let line = row.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        let start = start + row.len() - line.len();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = places.at(start);
        let ends = ["=", ": ", ":\t"].iter().filter_map(|end| line.find(end));
        let (key, value) = match ends.min() {
            Some(end) => (line[..end].trim_end(), Some(&line[end + 1..])),
            None => (line.trim_end(), None),
        };
        let key = match key.strip_prefix("export") {
            Some(rest) if rest.starts_with([' ', '\t']) => rest.trim_start(),
            _ => key,
        };
        if key.is_empty() {
            return fail("problem.key", at);
        }
        let Some(value) = value else {
            if key.contains(char::is_whitespace) {
                return fail("problem.equals", at);
            }
            let kind = Kind::Null;
            members.push((key.to_owned(), Node { kind, at }));
            continue;
        };
        let value = value.trim_start_matches([' ', '\t']);
        let quote = value.chars().next().filter(|c| "\"'`".contains(*c));
        let mut quoted = None;
        if let Some(quote) = quote {
            let open = next - value.len() + 1;
            let Some(length) = closing(&text[open..], quote) else {
                return fail("problem.string", places.at(open - 1));
            };
            let end = open + length + 1;
            let row = text[end..].find('\n').map_or(text.len(), |i| end + i + 1);
            let rest = text[end..row].trim();
            if rest.is_empty() || rest.starts_with('#') {
                next = row;
                quoted = Some(&text[open..end - 1]);
            }
        }
        let value = quoted.unwrap_or_else(|| {
            let comment = value.match_indices('#').map(|(i, _)| i);
            let comment = { comment }.find(|i| *i == 0 || value[..*i].ends_with([' ', '\t']));
            let value = value[..comment.unwrap_or(value.len())].trim_end();
            let inner = quote.and_then(|quote| value.strip_prefix(quote)?.strip_suffix(quote));
            inner.unwrap_or(value)
        });
        let value = value.replace("\r\n", "\n");
        let value = if quote == Some('"') {
            expand(&value)
        } else {
            value
        };
        let kind = Kind::Text(value);
        members.push((key.to_owned(), Node { kind, at }));
    }
    object(members)
}

/// The length of `text` before `quote`. A backslash keeps a double quote from closing.
fn closing(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    text.find(|c| {
        let found = c == quote && !escaped;
        escaped = c == '\\' && quote == '"' && !escaped;
        found
    })
}

/// `text` with its line breaks, quotes and backslashes for their escapes.
fn expand(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (c, if c == '\\' { chars.next() } else { None }) {
            (_, Some('n')) => out.push('\n'),
            (_, Some('r')) => out.push('\r'),
            (_, Some('t')) => out.push('\t'),
            (_, Some(c @ ('"' | '\\' | '$'))) => out.push(c),
            (_, Some(c)) => out.extend(['\\', c]),
            (c, None) => out.push(c),
        }
    }
    out
}
