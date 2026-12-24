//! Writes a [`Node`] as JSON, YAML, TOML or CSV, and describes it as a JSON Schema.

use crate::infer;
use crate::read;
use crate::value::{Kind, Node, Path, Seg};
use std::collections::{BTreeSet, HashMap};

/// Bytes of a YAML key on the line of its value. YAML allows 1024 characters.
const MAX_KEY: usize = 1000;

/// Why a value has no form in the target format.
pub struct Unfit {
    /// The locale key of the message.
    pub key: &'static str,
    pub path: Path,
}

/// JSON of `node`, with two spaces per level when `pretty`, where `NaN` and `Infinity` stay
/// words. Ends early once the text holds more than `limit` bytes.
pub fn json(node: &Node, pretty: bool, limit: usize) -> String {
    let mut out = String::new();
    write_json(node, pretty.then_some(0), limit, &mut out);
    out
}

/// JSON of `node` for a file.
pub fn json_file(node: &Node) -> Result<String, Unfit> {
    match infinite(node) {
        Some(path) => Err(Unfit {
            key: "unfit.json",
            path,
        }),
        None => Ok(json(node, true, usize::MAX) + "\n"),
    }
}

/// The path of the first number that is `NaN` or infinite.
fn infinite(node: &Node) -> Option<Path> {
    if let Kind::Number(n) = &node.kind {
        return n.ends_with(['N', 'y']).then(Path::new);
    }
    node.children().find_map(|(seg, child)| {
        let mut path = infinite(child)?;
        path.insert(0, seg);
        Some(path)
    })
}

fn write_json(node: &Node, level: Option<usize>, limit: usize, out: &mut String) {
    let inner = level.map(|n| n + 1);
    let line = |out: &mut String, level: Option<usize>| {
        if let Some(n) = level {
            out.push('\n');
            out.extend(std::iter::repeat_n("  ", n));
        }
    };
    match &node.kind {
        Kind::Null => *out += "null",
        Kind::Bool(b) => *out += if *b { "true" } else { "false" },
        Kind::Number(n) => *out += &read::number(n).unwrap_or_default(),
        Kind::Text(text) => quote(text, out),
        Kind::List(_) | Kind::Map(_) => {
            let map = matches!(node.kind, Kind::Map(_));
            out.push(if map { '{' } else { '[' });
            for (i, (seg, child)) in node.children().enumerate() {
                if out.len() > limit {
                    return;
                }
                if i > 0 {
                    out.push(',');
                }
                line(out, inner);
                if let Seg::Key(key) = seg {
                    quote(&key, out);
                    *out += if level.is_some() { ": " } else { ":" };
                }
                write_json(child, inner, limit, out);
            }
            if node.len() > 0 {
                line(out, level);
            }
            out.push(if map { '}' } else { ']' });
        }
    }
}

fn quote(text: &str, out: &mut String) {
    *out += &serde_json::Value::from(text).to_string();
}

/// The text of a scalar without quotes, or compact JSON.
pub fn plain(node: &Node) -> String {
    match &node.kind {
        Kind::Text(text) => text.clone(),
        Kind::Number(n) => n.to_string(),
        _ => json(node, false, usize::MAX),
    }
}

pub fn yaml(node: &Node) -> String {
    let mut out = String::new();
    write_yaml(node, 0, &mut out);
    out
}

/// Writes `node` with its lines after the first indented by `indent`.
fn write_yaml(node: &Node, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    match &node.kind {
        Kind::List(items) if !items.is_empty() => {
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    *out += &pad;
                }
                *out += "- ";
                write_yaml(item, indent + 2, out);
            }
        }
        Kind::Map(members) if !members.is_empty() => {
            for (i, (key, value)) in members.iter().enumerate() {
                if i > 0 {
                    *out += &pad;
                }
                let key = yaml_text(key);
                *out += &match key.len() > MAX_KEY {
                    true => format!("? {key}\n{pad}:"),
                    false => key + ":",
                };
                if value.len() > 0 {
                    *out += "\n";
                    *out += &pad;
                    *out += "  ";
                } else {
                    out.push(' ');
                }
                write_yaml(value, indent + 2, out);
            }
        }
        Kind::Text(text) if is_block(text) => {
            *out += if text.ends_with('\n') { "|\n" } else { "|-\n" };
            let pad = " ".repeat(indent.max(2));
            for line in text.lines() {
                if !line.is_empty() {
                    *out += &pad;
                    *out += line;
                }
                out.push('\n');
            }
        }
        Kind::Text(text) => *out += &(yaml_text(text) + "\n"),
        Kind::Number(n) => {
            match &**n {
                "NaN" => *out += ".nan",
                "Infinity" => *out += ".inf",
                "-Infinity" => *out += "-.inf",
                n => *out += &yaml_number(n),
            }
            out.push('\n');
        }
        _ => *out += &(json(node, false, usize::MAX) + "\n"),
    }
}

/// `n` with a fraction and a signed exponent, which YAML 1.1 needs to read `1e5` as a number.
fn yaml_number(n: &str) -> String {
    let Some((mantissa, exponent)) = n.split_once(['e', 'E']) else {
        return n.to_owned();
    };
    let fraction = if mantissa.contains('.') { "" } else { ".0" };
    let sign = if exponent.starts_with(['+', '-']) {
        ""
    } else {
        "+"
    };
    format!("{mantissa}{fraction}e{sign}{exponent}")
}

/// Whether some YAML readers take `c` for a line break, or refuse it.
fn is_special(c: char) -> bool {
    matches!(
        c,
        '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}' | '\u{feff}'
    )
}

/// Whether `text` has several lines that a YAML block scalar keeps as they are.
fn is_block(text: &str) -> bool {
    text.trim_end_matches('\n').contains('\n')
        && !text.ends_with("\n\n")
        && !text.starts_with([' ', '\t', '\n'])
        && !(text.chars()).any(|c| is_special(c) || c < ' ' && c != '\n' && c != '\t')
}

/// `text` as a YAML scalar on one line, quoted when it could be read as something else.
fn yaml_text(text: &str) -> String {
    let simple = text.starts_with(|c: char| c.is_alphabetic() || "_/".contains(c))
        && !text.ends_with(' ')
        && (text.chars()).all(|c| c.is_alphanumeric() || " _./@-".contains(c))
        && matches!(read::plain(text), Kind::Text(_))
        && !matches!(
            text.to_ascii_lowercase().as_str(),
            "y" | "n" | "yes" | "no" | "on" | "off"
        );
    if simple {
        return text.to_owned();
    }
    let mut quoted = String::new();
    quote(text, &mut quoted);
    let mut out = String::new();
    for c in quoted.chars() {
        match is_special(c) {
            true => out += &format!("\\u{:04x}", u32::from(c)),
            false => out.push(c),
        }
    }
    out
}

pub fn toml(node: &Node) -> Result<String, Unfit> {
    let mut path = Path::new();
    if !matches!(node.kind, Kind::Map(_)) {
        return Err(Unfit {
            key: "unfit.toml",
            path,
        });
    }
    let value = to_toml(node, &mut path)?;
    toml::to_string_pretty(&value).map_err(|_| Unfit {
        key: "unfit.toml",
        path,
    })
}

fn to_toml(node: &Node, path: &mut Path) -> Result<toml::Value, Unfit> {
    let unfit = |key, path: &Path| Unfit {
        key,
        path: path.clone(),
    };
    Ok(match &node.kind {
        Kind::Null => return Err(unfit("unfit.null", path)),
        Kind::Bool(b) => (*b).into(),
        Kind::Number(n) if n.contains(['.', 'e', 'E', 'y', 'N']) => match n.parse::<f64>() {
            Ok(f) if f.is_finite() || n.ends_with(['y', 'N']) => f.into(),
            _ => return Err(unfit("unfit.number", path)),
        },
        Kind::Number(n) => n
            .parse::<i64>()
            .map_err(|_| unfit("unfit.number", path))?
            .into(),
        Kind::Text(text) => text.as_str().into(),
        Kind::List(_) | Kind::Map(_) => {
            let mut items = Vec::new();
            let mut table = toml::Table::new();
            for (seg, child) in node.children() {
                path.push(seg);
                let value = to_toml(child, path)?;
                match path.pop() {
                    Some(Seg::Key(key)) => drop(table.insert(key, value)),
                    _ => items.push(value),
                }
            }
            match node.kind {
                Kind::Map(_) => table.into(),
                _ => items.into(),
            }
        }
    })
}

/// CSV with a row per item. The members of the items are the columns.
pub fn csv(node: &Node) -> Result<String, Unfit> {
    let unfit = |path| Unfit {
        key: "unfit.csv",
        path,
    };
    let rows = match &node.kind {
        Kind::List(items) => items.iter().collect(),
        Kind::Map(_) => vec![node],
        _ => return Err(unfit(Path::new())),
    };
    let same = |a: &Node, b: &Node| {
        a.is_container() == b.is_container()
            && matches!(a.kind, Kind::Map(_)) == matches!(b.kind, Kind::Map(_))
    };
    if let Some(i) = rows.iter().position(|row| !same(row, rows[0])) {
        return Err(unfit(vec![Seg::Index(i)]));
    }
    let mut out = String::new();
    let mut line = |cells: Vec<String>| {
        let cells: Vec<String> = (cells.into_iter())
            .map(|cell| match cell.contains([',', '"', '\n', '\r']) {
                true => format!("\"{}\"", cell.replace('"', "\"\"")),
                false => cell,
            })
            .collect();
        out += match cells.join(",").as_str() {
            "" if cells.len() == 1 => "\"\"",
            row => row,
        };
        out.push('\n');
    };
    let cell = |node: &Node| match node.kind {
        Kind::Null => String::new(),
        _ => plain(node),
    };
    let mut names: Vec<&str> = Vec::new();
    let mut known = HashMap::new();
    for row in &rows {
        if let Kind::Map(members) = &row.kind {
            for (key, _) in members {
                known.entry(key.as_str()).or_insert_with(|| {
                    names.push(key);
                    names.len() - 1
                });
            }
        }
    }
    if !names.is_empty() {
        line(names.iter().map(|n| (*n).to_owned()).collect());
    }
    for row in rows {
        line(match &row.kind {
            Kind::Map(members) => {
                let mut cells = vec![String::new(); names.len()];
                for (key, value) in members {
                    cells[known[key.as_str()]] = cell(value);
                }
                cells
            }
            Kind::List(items) => items.iter().map(cell).collect(),
            _ => vec![cell(row)],
        });
    }
    Ok(out)
}

/// A JSON Schema that `node` meets, with the items of a list described together.
pub fn schema(node: &Node) -> Node {
    let mut shape = Shape::default();
    shape.add(node);
    let Kind::Map(mut members) = shape.node().kind else {
        return Node::default();
    };
    let draft = Node::from("https://json-schema.org/draft/2020-12/schema");
    members.insert(0, ("$schema".to_owned(), draft));
    Kind::Map(members).into()
}

/// What the values at one place have in common.
#[derive(Default)]
struct Shape {
    types: BTreeSet<&'static str>,
    /// The format of every text so far, `None` inside when they differ.
    format: Option<Option<&'static str>>,
    /// The members in order of appearance, with how many objects have them.
    members: Vec<(String, Shape, usize)>,
    index: HashMap<String, usize>,
    objects: usize,
    items: Option<Box<Shape>>,
}

impl Shape {
    fn add(&mut self, node: &Node) {
        self.types.insert(match &node.kind {
            Kind::Null => "null",
            Kind::Bool(_) => "boolean",
            Kind::Number(n) if n.contains(['.', 'e', 'y', 'N']) => "number",
            Kind::Number(_) => "integer",
            Kind::Text(_) => "string",
            Kind::List(_) => "array",
            Kind::Map(_) => "object",
        });
        match &node.kind {
            Kind::Text(text) => {
                let format = infer::format(text);
                self.format = Some(match self.format {
                    Some(known) if known != format => None,
                    _ => format,
                });
            }
            Kind::List(items) => {
                let shape = self.items.get_or_insert_default();
                items.iter().for_each(|item| shape.add(item));
            }
            Kind::Map(members) => {
                self.objects += 1;
                for (key, value) in members {
                    let next = self.members.len();
                    let i = *self.index.entry(key.clone()).or_insert(next);
                    if i == next {
                        self.members.push((key.clone(), Shape::default(), 0));
                    }
                    self.members[i].1.add(value);
                    self.members[i].2 += 1;
                }
            }
            _ => {}
        }
    }

    fn node(&self) -> Node {
        let mut types = self.types.clone();
        if types.contains("number") {
            types.remove("integer");
        }
        let mut out: Vec<(String, Node)> = Vec::new();
        let mut put = |key: &str, value: Node| out.push((key.to_owned(), value));
        let mut names: Vec<Node> = types.iter().map(|t| Node::from(*t)).collect();
        match names.len() {
            0 => {}
            1 => put("type", names.remove(0)),
            _ => put("type", names.into()),
        }
        if let Some(Some(format)) = self.format {
            put("format", format.into());
        }
        if self.objects > 0 {
            let members = (self.members.iter()).map(|(k, shape, _)| (k.clone(), shape.node()));
            put("properties", Kind::Map(members.collect()).into());
            let required: Vec<Node> = (self.members.iter())
                .filter(|(.., count)| *count >= self.objects)
                .map(|(k, ..)| k.as_str().into())
                .collect();
            if !required.is_empty() {
                put("required", required.into());
            }
        }
        if let Some(items) = &self.items {
            put("items", items.node());
        }
        Kind::Map(out).into()
    }
}
