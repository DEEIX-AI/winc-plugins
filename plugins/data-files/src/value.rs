//! The value tree a document is read into, and paths to its values.

use jsonpath_rust::query::queryable::Queryable;

/// A value and where it starts in the source, which is the key of a member.
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub kind: Kind,
    /// Line and column, both starting at 1. The column counts characters.
    pub at: (u32, u32),
}

#[derive(Clone, Debug, Default)]
pub enum Kind {
    #[default]
    Null,
    Bool(bool),
    /// The digits in JSON syntax, or `NaN`, `Infinity` or `-Infinity`. Only a whole number
    /// from YAML can start with zeros.
    Number(Box<str>),
    Text(String),
    List(Vec<Node>),
    Map(Vec<(String, Node)>),
}

/// One step of a path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Seg {
    Key(String),
    Index(usize),
}

pub type Path = Vec<Seg>;

impl From<Kind> for Node {
    fn from(kind: Kind) -> Self {
        Self { kind, at: (0, 0) }
    }
}

impl Node {
    pub fn is_container(&self) -> bool {
        matches!(self.kind, Kind::List(_) | Kind::Map(_))
    }

    /// The number of items or members.
    pub fn len(&self) -> usize {
        match &self.kind {
            Kind::List(items) => items.len(),
            Kind::Map(members) => members.len(),
            _ => 0,
        }
    }

    /// The child at `index` and the step that leads to it.
    pub fn child(&self, index: usize) -> Option<(Seg, &Node)> {
        match &self.kind {
            Kind::List(items) => Some((Seg::Index(index), items.get(index)?)),
            Kind::Map(members) => {
                let (key, node) = members.get(index)?;
                Some((Seg::Key(key.clone()), node))
            }
            _ => None,
        }
    }

    pub fn children(&self) -> impl Iterator<Item = (Seg, &Node)> {
        (0..self.len()).filter_map(|i| self.child(i))
    }

    /// The member `key`.
    pub fn member(&self, key: &str) -> Option<&Node> {
        match &self.kind {
            Kind::Map(members) => members.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn step(&self, seg: &Seg) -> Option<&Node> {
        match (seg, &self.kind) {
            (Seg::Key(key), _) => self.member(key),
            (Seg::Index(i), Kind::List(items)) => items.get(*i),
            _ => None,
        }
    }

    pub fn at_path(&self, path: &[Seg]) -> Option<&Node> {
        path.iter().try_fold(self, |node, seg| node.step(seg))
    }
}

impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        match (&self.kind, &other.kind) {
            (Kind::Null, Kind::Null) => true,
            (Kind::Bool(a), Kind::Bool(b)) => a == b,
            (Kind::Number(a), Kind::Number(b)) => {
                let whole = |t: &str| !t.contains(['.', 'e', 'E']);
                a == b || !(whole(a) && whole(b)) && a.parse::<f64>() == b.parse::<f64>()
            }
            (Kind::Text(a), Kind::Text(b)) => a == b,
            (Kind::List(a), Kind::List(b)) => a == b,
            (Kind::Map(a), Kind::Map(b)) => {
                a.len() == b.len() && a.iter().all(|(k, v)| other.member(k) == Some(v))
            }
            _ => false,
        }
    }
}

/// `path` in JSONPath syntax, such as `$.users[0]['first name']`.
pub fn show(path: &[Seg]) -> String {
    let mut out = String::from("$");
    for seg in path {
        match seg {
            Seg::Index(i) => out += &format!("[{i}]"),
            Seg::Key(key) if is_name(key) => {
                out.push('.');
                out += key;
            }
            Seg::Key(key) => {
                let quoted = key.replace('\\', "\\\\").replace('\'', "\\'");
                out += &format!("['{}']", one_line(&quoted));
            }
        }
    }
    out
}

/// `key` with its control characters as escapes.
pub fn one_line(key: &str) -> String {
    let escape = |c: char| match c {
        '\n' => "\\n".to_owned(),
        '\r' => "\\r".to_owned(),
        '\t' => "\\t".to_owned(),
        c if c < ' ' => format!("\\u{:04x}", c as u32),
        c => c.to_string(),
    };
    key.chars().map(escape).collect()
}

fn is_name(key: &str) -> bool {
    key.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && key.chars().all(|c| c.is_alphanumeric() || c == '_')
}

macro_rules! from {
    ($($from:ty => |$v:ident| $kind:expr),* $(,)?) => {
        $(impl From<$from> for Node {
            fn from($v: $from) -> Self {
                Node::from($kind)
            }
        })*
    };
}

from! {
    &str => |v| Kind::Text(v.to_owned()),
    String => |v| Kind::Text(v),
    bool => |v| Kind::Bool(v),
    i64 => |v| Kind::Number(v.to_string().into()),
    f64 => |v| Kind::Number(v.to_string().into()),
    Vec<Node> => |v| Kind::List(v),
}

impl Queryable for Node {
    fn get(&self, key: &str) -> Option<&Self> {
        self.member(key)
    }

    fn as_array(&self) -> Option<&Vec<Self>> {
        match &self.kind {
            Kind::List(items) => Some(items),
            _ => None,
        }
    }

    fn as_object(&self) -> Option<Vec<(&str, &Self)>> {
        match &self.kind {
            Kind::Map(members) => Some(members.iter().map(|(k, v)| (k.as_str(), v)).collect()),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match &self.kind {
            Kind::Text(text) => Some(text),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match &self.kind {
            Kind::Number(n) => n.parse().ok(),
            _ => None,
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match &self.kind {
            Kind::Number(n) => n.parse().ok(),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self.kind {
            Kind::Bool(b) => Some(b),
            _ => None,
        }
    }

    fn null() -> Self {
        Self::default()
    }
}
