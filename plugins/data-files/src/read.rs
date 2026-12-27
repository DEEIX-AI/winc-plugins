//! Reads a document into a [`Node`]. JSON, YAML and TOML are read here.

use crate::ini;
use crate::value::{Kind, Node};
use crate::xml::xml;
use saphyr_parser::{Event, Parser, ScalarStyle};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use toml::de::{DeTable, DeValue};

/// The languages that [`read`] takes, by the names of Winc.
pub const LANGUAGES: [&str; 7] = ["json", "yaml", "toml", "xml", "ini", "properties", "dotenv"];
pub const MAX_DEPTH: usize = 200;
/// Values that the aliases of a YAML document may add.
const MAX_ALIASED: usize = 1_000_000;

/// Why a document could not be read, or what it repeats.
pub struct Problem {
    /// The locale key of the message.
    pub key: &'static str,
    /// The parser's own words or the repeated key, empty when `key` says everything.
    pub detail: String,
    pub at: (u32, u32),
}

pub type Read<T> = Result<T, Problem>;

/// Whether each line of the file `name` is a JSON value.
pub fn has_lines(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(".jsonl") || name.ends_with(".ndjson")
}

/// Reads `text` of the language `language`. `lines` reads any number of JSON values.
/// The problem is the first key that an object repeats.
pub fn read(text: &str, language: &str, lines: bool) -> Read<(Node, Option<Problem>)> {
    let mut node = match language {
        "yaml" => yaml(text),
        "toml" => toml(text),
        "xml" => xml(text),
        "ini" => ini::ini(text),
        "properties" => ini::properties(text),
        "dotenv" => ini::dotenv(text),
        _ => json(text, lines),
    }?;
    let mut repeated = None;
    keep_last(&mut node, &mut repeated);
    Ok((node, repeated))
}

/// Removes the values of `node` that a later one with the same key replaces.
fn keep_last(node: &mut Node, repeated: &mut Option<Problem>) {
    match &mut node.kind {
        Kind::List(items) => {
            for item in items {
                keep_last(item, repeated);
            }
        }
        Kind::Map(members) => {
            let mut keys = HashSet::new();
            let mut kept: Vec<bool> = (members.iter().rev())
                .map(|(key, _)| keys.insert(key.as_str()))
                .collect();
            if let Some(i) = kept.iter().rposition(|kept| !kept) {
                let (key, value) = &members[members.len() - 1 - i];
                repeated.get_or_insert_with(|| Problem {
                    key: "problem.repeated",
                    detail: key.clone(),
                    at: value.at,
                });
                members.retain(|_| kept.pop() == Some(true));
            }
            for (_, value) in members {
                keep_last(value, repeated);
            }
        }
        _ => {}
    }
}

/// Puts the values with the same key into one list, in the place of the first.
pub fn grouped(members: Vec<(String, Node)>) -> Vec<(String, Node)> {
    let mut out: Vec<(String, Node)> = Vec::new();
    // The place of each key in `out`, and whether its values are in a list already.
    let mut index: HashMap<String, (usize, bool)> = HashMap::new();
    for (key, node) in members {
        let Some((i, many)) = index.get_mut(&key) else {
            index.insert(key.clone(), (out.len(), false));
            out.push((key, node));
            continue;
        };
        let list = &mut out[*i].1;
        if !*many {
            let at = list.at;
            let first = std::mem::take(list);
            let kind = Kind::List(vec![first]);
            (*list, *many) = (Node { kind, at }, true);
        }
        if let Kind::List(items) = &mut list.kind {
            items.push(node);
        }
    }
    out
}

/// Reads one JSON value. Comments, trailing commas and the other additions of JSON5
/// are accepted.
pub fn json(text: &str, lines: bool) -> Read<Node> {
    let mut json = Json {
        text,
        i: 0,
        mark: (0, 1, 1),
    };
    json.space()?;
    if lines {
        let mut items = Vec::new();
        while json.peek().is_some() {
            items.push(json.value(1)?);
            json.space()?;
        }
        return Ok(Node {
            kind: Kind::List(items),
            at: (1, 1),
        });
    }
    if json.peek().is_none() {
        return json.fail("empty");
    }
    let node = json.value(0)?;
    json.space()?;
    match json.peek() {
        Some(_) => json.fail("problem.extra"),
        None => Ok(node),
    }
}

struct Json<'a> {
    text: &'a str,
    i: usize,
    /// A byte offset at or before `i`, and its line and column.
    mark: (usize, u32, u32),
}

impl Json<'_> {
    fn peek(&self) -> Option<char> {
        self.text[self.i..].chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += c.len_utf8();
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.i += c.len_utf8();
        }
        found
    }

    fn at(&mut self) -> (u32, u32) {
        let (from, mut line, mut column) = self.mark;
        for c in self.text[from..self.i].chars() {
            if c == '\n' {
                (line, column) = (line + 1, 1);
            } else {
                column += 1;
            }
        }
        self.mark = (self.i, line, column);
        (line, column)
    }

    fn fail<T>(&mut self, key: &'static str) -> Read<T> {
        Err(Problem {
            key,
            detail: String::new(),
            at: self.at(),
        })
    }

    /// Skips white space and comments.
    fn space(&mut self) -> Read<()> {
        loop {
            let rest = &self.text[self.i..];
            let skip = if rest.starts_with(|c: char| c.is_whitespace() || c == '\u{feff}') {
                rest.len()
                    - rest
                        .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
                        .len()
            } else if rest.starts_with("//") {
                rest.find('\n').unwrap_or(rest.len())
            } else if let Some(comment) = rest.strip_prefix("/*") {
                match comment.find("*/") {
                    Some(end) => end + 4,
                    None => return self.fail("problem.comment"),
                }
            } else {
                return Ok(());
            };
            self.i += skip;
        }
    }

    fn value(&mut self, depth: usize) -> Read<Node> {
        let at = self.at();
        if depth > MAX_DEPTH {
            return self.fail("problem.deep");
        }
        let kind = match self.peek() {
            None => return self.fail("problem.end"),
            Some('{') => {
                self.i += 1;
                Kind::Map(self.sequence('}', |json| {
                    let at = json.at();
                    let key = match json.peek() {
                        Some('"' | '\'') => json.string()?,
                        _ => json.word("problem.key")?.to_owned(),
                    };
                    json.space()?;
                    if !json.eat(':') {
                        return json.fail("problem.colon");
                    }
                    json.space()?;
                    let kind = json.value(depth + 1)?.kind;
                    Ok((key, Node { kind, at }))
                })?)
            }
            Some('[') => {
                self.i += 1;
                Kind::List(self.sequence(']', |json| json.value(depth + 1))?)
            }
            Some('"' | '\'') => Kind::Text(self.string()?),
            Some(_) => {
                let start = self.i;
                match self.word("problem.value")? {
                    "null" => Kind::Null,
                    "true" => Kind::Bool(true),
                    "false" => Kind::Bool(false),
                    word => {
                        let digits = word.trim_start_matches(['+', '-']).as_bytes();
                        let octal =
                            digits.len() > 1 && digits[0] == b'0' && digits[1].is_ascii_digit();
                        match number(word) {
                            Some(n) if !octal => Kind::Number(n),
                            _ => {
                                self.i = start;
                                return self.fail("problem.value");
                            }
                        }
                    }
                }
            }
        };
        Ok(Node { kind, at })
    }

    /// Reads comma separated items up to `close`.
    fn sequence<T>(
        &mut self,
        close: char,
        mut item: impl FnMut(&mut Self) -> Read<T>,
    ) -> Read<Vec<T>> {
        let mut items = Vec::new();
        loop {
            self.space()?;
            if self.eat(close) {
                return Ok(items);
            }
            items.push(item(self)?);
            self.space()?;
            if !self.eat(',') && self.peek() != Some(close) {
                return self.fail(match self.peek() {
                    None => "problem.end",
                    Some(_) => "problem.comma",
                });
            }
        }
    }

    /// Reads a word or number without quotes.
    fn word(&mut self, problem: &'static str) -> Read<&str> {
        let start = self.i;
        let rest = &self.text[start..];
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || "+-._$".contains(c)))
            .unwrap_or(rest.len());
        if end == 0 {
            return self.fail(problem);
        }
        self.i += end;
        Ok(&self.text[start..start + end])
    }

    fn string(&mut self) -> Read<String> {
        let quote = self.next();
        let mut out = String::new();
        loop {
            match self.next() {
                None => return self.fail("problem.string"),
                c if c == quote => return Ok(out),
                Some('\n') => {
                    self.i -= 1;
                    return self.fail("problem.string");
                }
                Some('\\') => match self.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('b') => out.push('\u{8}'),
                    Some('f') => out.push('\u{c}'),
                    Some('v') => out.push('\u{b}'),
                    Some('0') => out.push('\0'),
                    Some('\n') => {}
                    Some('\r') => drop(self.eat('\n')),
                    Some('x') => {
                        let Some(code) = self.hex(0, 2) else {
                            return self.fail("problem.escape");
                        };
                        self.i += 2;
                        out.push(char::from(code as u8));
                    }
                    Some('u') => out.push(self.unicode()?),
                    Some(c) => out.push(c),
                    None => return self.fail("problem.string"),
                },
                Some(c) => out.push(c),
            }
        }
    }

    /// Reads the digits after `\u`, and a second escape when both form one character.
    fn unicode(&mut self) -> Read<char> {
        let Some(high) = self.hex(0, 4) else {
            return self.fail("problem.escape");
        };
        self.i += 4;
        if (0xd800..0xdc00).contains(&high)
            && self.text[self.i..].starts_with("\\u")
            && let Some(low @ 0xdc00..0xe000) = self.hex(2, 4)
        {
            self.i += 6;
            let code = 0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00);
            return Ok(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        Ok(char::from_u32(high).unwrap_or(char::REPLACEMENT_CHARACTER))
    }

    fn hex(&self, skip: usize, len: usize) -> Option<u32> {
        let digits = self.text.get(self.i + skip..self.i + skip + len)?;
        let valid = digits.bytes().all(|b| b.is_ascii_hexdigit());
        valid.then(|| u32::from_str_radix(digits, 16).ok())?
    }
}

/// `word` as a number in JSON syntax. Accepts the forms of JSON5 and YAML too.
pub fn number(word: &str) -> Option<Box<str>> {
    let (sign, rest) = match word.as_bytes().first()? {
        b'-' => ("-", &word[1..]),
        b'+' => ("", &word[1..]),
        _ => ("", word),
    };
    let radix = |digits: &str, radix| {
        let n = u128::from_str_radix(digits, radix).ok()?;
        (!digits.starts_with('+')).then(|| format!("{sign}{n}").into())
    };
    match rest {
        "NaN" | ".nan" | ".NaN" | ".NAN" => return Some("NaN".into()),
        "Infinity" | ".inf" | ".Inf" | ".INF" => return Some(format!("{sign}Infinity").into()),
        _ => {}
    }
    if let Some(digits) = rest.strip_prefix("0x").or(rest.strip_prefix("0X")) {
        return radix(digits, 16);
    }
    if let Some(digits) = rest.strip_prefix("0o") {
        return radix(digits, 8);
    }
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let (mantissa, exponent) = match rest.find(['e', 'E']) {
        Some(i) => (&rest[..i], Some(&rest[i + 1..])),
        None => (rest, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if !digits(whole) || !digits(fraction) || whole.is_empty() && fraction.is_empty() {
        return None;
    }
    let whole = match whole.trim_start_matches('0') {
        "" => "0",
        whole => whole,
    };
    let mut out = format!("{sign}{whole}");
    if !fraction.is_empty() {
        out += ".";
        out += fraction;
    }
    if let Some(exponent) = exponent {
        let bare = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        if bare.is_empty() || !digits(bare) {
            return None;
        }
        out += "e";
        out += exponent;
    }
    Some(out.into())
}

/// The value of an unquoted YAML scalar. A whole number keeps its leading zeros, which some
/// tools read as octal.
pub fn plain(text: &str) -> Kind {
    match text {
        "" | "~" | "null" | "Null" | "NULL" => Kind::Null,
        "true" | "True" | "TRUE" => Kind::Bool(true),
        "false" | "False" | "FALSE" => Kind::Bool(false),
        "NaN" | "Infinity" | "+Infinity" | "-Infinity" => Kind::Text(text.to_owned()),
        "+NaN" | "-NaN" | "+.nan" | "-.nan" | "+.NaN" | "-.NaN" | "+.NAN" | "-.NAN" => {
            Kind::Text(text.to_owned())
        }
        _ if text.bytes().all(|b| b.is_ascii_digit()) => Kind::Number(text.into()),
        _ => match number(text) {
            Some(n) => Kind::Number(n),
            None => Kind::Text(text.to_owned()),
        },
    }
}

/// A YAML list or mapping whose end was not read yet.
struct Open {
    node: Node,
    anchor: usize,
    /// The key whose value is read next, and its line and column.
    key: Option<(String, (u32, u32))>,
    /// Whether `key` is the merge key `<<`.
    merge: bool,
    /// The values of the merge keys.
    merged: Vec<Node>,
}

/// Reads a YAML stream. More than one document becomes a list.
fn yaml(text: &str) -> Read<Node> {
    let mut documents = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut anchors: HashMap<usize, (Node, usize)> = HashMap::new();
    let mut aliased = 0;
    for event in Parser::new_from_str(text) {
        let (event, span) = event.map_err(|e| Problem {
            key: "problem.syntax",
            detail: e.info().to_owned(),
            at: (e.marker().line() as u32, e.marker().col() as u32 + 1),
        })?;
        let at = (span.start.line() as u32, span.start.col() as u32 + 1);
        let fail = |key| {
            Err(Problem {
                key,
                detail: String::new(),
                at,
            })
        };
        let merge_key = matches!(&event, Event::Scalar(v, ScalarStyle::Plain, ..) if v == "<<");
        let (node, anchor) = match event {
            Event::Scalar(value, style, anchor, tag) => {
                let string = tag.is_some_and(|t| !t.is_yaml_core_schema() || t.suffix == "str");
                let kind = if style == ScalarStyle::Plain && !string {
                    plain(&value)
                } else {
                    Kind::Text(value.into_owned())
                };
                (Node { kind, at }, anchor)
            }
            Event::SequenceStart(anchor, ..) | Event::MappingStart(anchor, ..) => {
                if open.len() >= MAX_DEPTH {
                    return fail("problem.deep");
                }
                let kind = match event {
                    Event::SequenceStart(..) => Kind::List(Vec::new()),
                    _ => Kind::Map(Vec::new()),
                };
                open.push(Open {
                    node: Node { kind, at },
                    anchor,
                    key: None,
                    merge: false,
                    merged: Vec::new(),
                });
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => {
                let Some(mut done) = open.pop() else { continue };
                merge(&mut done.node, done.merged);
                (done.node, done.anchor)
            }
            Event::Alias(id) => {
                let Some((node, anchor_depth)) = anchors.get(&id) else {
                    return fail("problem.alias");
                };
                if open.len() + *anchor_depth > MAX_DEPTH {
                    return fail("problem.deep");
                }
                aliased += size(node);
                if aliased > MAX_ALIASED {
                    return fail("problem.aliases");
                }
                let kind = node.kind.clone();
                (Node { kind, at }, 0)
            }
            _ => continue,
        };
        if anchor > 0 {
            aliased += size(&node);
            if aliased > MAX_ALIASED {
                return fail("problem.aliases");
            }
            let d = depth(&node);
            anchors.insert(anchor, (node.clone(), d));
        }
        match open.last_mut() {
            None => documents.push(node),
            Some(parent) => match &mut parent.node.kind {
                Kind::List(items) => items.push(node),
                Kind::Map(members) => match parent.key.take() {
                    Some(_) if parent.merge && node.is_container() => parent.merged.push(node),
                    Some((key, at)) => {
                        let kind = node.kind;
                        members.push((key, Node { kind, at }));
                    }
                    None => {
                        parent.key = Some((crate::write::plain(&node), node.at));
                        parent.merge = merge_key;
                    }
                },
                _ => {}
            },
        }
    }
    match documents.len() {
        0 => Err(Problem {
            key: "empty",
            detail: String::new(),
            at: (1, 1),
        }),
        1 => Ok(documents.remove(0)),
        _ => Ok(Node {
            kind: Kind::List(documents),
            at: (1, 1),
        }),
    }
}

/// The number of values in `node`, itself included.
pub fn size(node: &Node) -> usize {
    1 + node.children().map(|(_, child)| size(child)).sum::<usize>()
}

/// The nesting depth of containers in `node`.
fn depth(node: &Node) -> usize {
    match &node.kind {
        Kind::List(items) => 1 + items.iter().map(depth).max().unwrap_or(0),
        Kind::Map(members) => 1 + members.iter().map(|(_, v)| depth(v)).max().unwrap_or(0),
        _ => 0,
    }
}

/// Adds the members of the mappings in `merged` that `node` lacks.
fn merge(node: &mut Node, merged: Vec<Node>) {
    let Kind::Map(members) = &mut node.kind else {
        return;
    };
    let sources = merged.into_iter().flat_map(|source| match source.kind {
        Kind::List(items) => items,
        kind => vec![kind.into()],
    });
    for mut source in sources {
        keep_last(&mut source, &mut None);
        let Kind::Map(added) = source.kind else {
            continue;
        };
        for (key, value) in added {
            if !members.iter().any(|(k, _)| *k == key) {
                members.push((key, value));
            }
        }
    }
}

fn toml(text: &str) -> Read<Node> {
    let places = Places::new(text);
    let fail = |e: toml::de::Error| Problem {
        key: "problem.syntax",
        detail: e.message().to_owned(),
        at: places.at(e.span().map_or(0, |s| s.start)),
    };
    // `DeTable` accepts some words that are no numbers.
    toml::from_str::<serde_json::Value>(text).map_err(fail)?;
    let table = DeTable::parse(text).map_err(fail)?;
    let kind = toml_table(table.get_ref(), &places);
    Ok(Node { kind, at: (1, 1) })
}

fn toml_table(table: &DeTable, places: &Places) -> Kind {
    let members = table.iter().map(|(key, value)| {
        let at = places.at(key.span().start);
        let kind = toml_value(value.get_ref(), places);
        (key.get_ref().to_string(), Node { kind, at })
    });
    Kind::Map(members.collect())
}

fn toml_value(value: &DeValue, places: &Places) -> Kind {
    match value {
        DeValue::String(text) => Kind::Text(text.to_string()),
        DeValue::Integer(n) => {
            let decimal = i128::from_str_radix(n.as_str(), n.radix()).map(|n| n.to_string());
            Kind::Number(decimal.unwrap_or_else(|_| n.as_str().to_owned()).into())
        }
        DeValue::Float(n) => {
            let word = match n.as_str().trim_start_matches(['+', '-']) {
                "nan" => ".nan".to_owned(),
                "inf" => n.as_str().replace("inf", ".inf"),
                _ => n.as_str().to_owned(),
            };
            Kind::Number(number(&word).unwrap_or(word.into()))
        }
        DeValue::Boolean(b) => Kind::Bool(*b),
        DeValue::Datetime(date) => Kind::Text(date.to_string()),
        DeValue::Array(items) => {
            let items = items.iter().map(|item| Node {
                kind: toml_value(item.get_ref(), places),
                at: places.at(item.span().start),
            });
            Kind::List(items.collect())
        }
        DeValue::Table(table) => toml_table(table, places),
    }
}

/// Turns byte offsets of a text into lines and columns.
pub struct Places<'a> {
    text: &'a str,
    lines: Vec<usize>,
    /// The last byte offset that was asked for, and its column.
    last: Cell<(usize, usize)>,
}

impl<'a> Places<'a> {
    pub fn new(text: &'a str) -> Self {
        let breaks = text.match_indices('\n').map(|(i, _)| i + 1);
        Self {
            text,
            lines: std::iter::once(0).chain(breaks).collect(),
            last: Cell::new((0, 1)),
        }
    }

    pub fn at(&self, byte: usize) -> (u32, u32) {
        let line = self.lines.partition_point(|start| *start <= byte).max(1);
        let start = self.lines[line - 1];
        let next = self.lines.get(line).copied().unwrap_or(usize::MAX);
        let (last, column) = match self.last.get() {
            (last, column) if (start..next).contains(&last) => (last, column),
            _ => (start, 1),
        };
        let count = |from, to| self.text.get(from..to).map(|t| t.chars().count());
        let column = match byte < last {
            true => count(byte, last).map(|n| column - n),
            false => count(last, byte).map(|n| column + n),
        };
        if let Some(column) = column {
            self.last.set((byte, column));
        }
        (line as u32, column.unwrap_or(1) as u32)
    }
}

#[test]
fn yaml_rejects_chained_alias_depth() {
    let mut text = String::from("a0: &a0 [1]\n");
    for i in 1..=MAX_DEPTH + 5 {
        text.push_str(&format!("a{i}: &a{i} [*a{}]\n", i - 1));
    }
    match yaml(&text) {
        Err(err) => assert_eq!(err.key, "problem.deep"),
        Ok(_) => panic!("expected chained YAML alias depth to be rejected"),
    }
    assert!(yaml("a0: &a0 [1]\na1: [*a0]\n").is_ok());
}
