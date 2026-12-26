//! Reads XML into a [`Node`], and a property list into the values it stands for.

use crate::read::{MAX_DEPTH, Places, Problem, Read, grouped, number};
use crate::value::{Kind, Node};
use roxmltree::{Document, Error, Node as Element, ParsingOptions};

/// The key of a text beside attributes or elements.
const TEXT: &str = "#text";

pub fn xml(text: &str) -> Read<Node> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let document = Document::parse_with_options(text, options).map_err(|e| Problem {
        key: match e {
            Error::NoRootNode => "empty",
            _ => "problem.syntax",
        },
        detail: e.to_string().replace(&format!(" at {}", e.pos()), ""),
        at: (e.pos().row, e.pos().col),
    })?;
    let reader = Reader {
        text,
        places: Places::new(text),
    };
    let root = document.root_element();
    if root.has_tag_name("plist") {
        return match elements(root).next() {
            Some(value) => reader.property(value, 0),
            None => Ok(Kind::Null.into()),
        };
    }
    let member = (reader.name(root), reader.element(root, 1)?);
    Ok(Node {
        kind: Kind::Map(vec![member]),
        at: (1, 1),
    })
}

fn elements<'a, 'i>(node: Element<'a, 'i>) -> impl Iterator<Item = Element<'a, 'i>> {
    node.children().filter(Element::is_element)
}

/// All text directly inside `node`.
fn content(node: Element) -> String {
    let texts = node.children().filter(Element::is_text);
    texts.filter_map(|child| child.text()).collect()
}

struct Reader<'a> {
    text: &'a str,
    places: Places<'a>,
}

impl Reader<'_> {
    fn at(&self, node: Element) -> (u32, u32) {
        self.places.at(node.range().start)
    }

    /// The name of `node` with its prefix.
    fn name(&self, node: Element) -> String {
        let tag = &self.text[node.range().start + 1..];
        let end = tag.find(|c: char| c.is_whitespace() || c == '>' || c == '/');
        tag[..end.unwrap_or(tag.len())].to_owned()
    }

    fn deep(&self, node: Element, depth: usize) -> Read<()> {
        match depth > MAX_DEPTH {
            true => Err(Problem {
                key: "problem.deep",
                detail: String::new(),
                at: self.at(node),
            }),
            false => Ok(()),
        }
    }

    /// The text of `node`, or an object of its attributes with `@`, its elements and its text.
    fn element(&self, node: Element, depth: usize) -> Read<Node> {
        self.deep(node, depth)?;
        let at = self.at(node);
        let mut members = self.namespaces(node);
        for attribute in node.attributes() {
            let name = attribute.range_qname();
            let value = Node {
                kind: Kind::Text(attribute.value().to_owned()),
                at: self.places.at(name.start),
            };
            members.push((format!("@{}", &self.text[name]), value));
        }
        if members.is_empty() && elements(node).next().is_none() {
            let kind = Kind::Text(content(node).trim().to_owned());
            return Ok(Node { kind, at });
        }
        for child in node.children() {
            if child.is_element() {
                members.push((self.name(child), self.element(child, depth + 1)?));
            } else if child.is_text()
                && let Some(text) = child.text().map(str::trim)
                && !text.is_empty()
            {
                let kind = Kind::Text(text.to_owned());
                let range = child.range();
                let start = range.end - self.text[range.clone()].trim_start().len();
                let at = self.places.at(start);
                members.push((TEXT.to_owned(), Node { kind, at }));
            }
        }
        let kind = Kind::Map(grouped(members));
        Ok(Node { kind, at })
    }

    /// The namespaces that `node` itself declares.
    fn namespaces(&self, node: Element) -> Vec<(String, Node)> {
        let range = node.range();
        // A child that comes from an entity may lie in front of the element.
        let starts = node.children().map(|child| child.range().start);
        let end = starts.filter(|start| *start > range.start).min();
        let tag = &self.text[range.start..end.unwrap_or(range.end)];
        if !tag.contains("xmlns") {
            return Vec::new();
        }
        let declared = node.namespaces().filter_map(|space| {
            let name = match space.name() {
                Some(prefix) => format!("xmlns:{prefix}"),
                None => "xmlns".to_owned(),
            };
            let (i, _) = tag
                .match_indices(&name)
                .find(|(i, _)| tag[i + name.len()..].trim_start().starts_with('='))?;
            let kind = Kind::Text(space.uri().to_owned());
            let at = self.places.at(range.start + i);
            Some((format!("@{name}"), Node { kind, at }))
        });
        declared.collect()
    }

    /// The value of the element `node` of a property list.
    fn property(&self, node: Element, depth: usize) -> Read<Node> {
        self.deep(node, depth)?;
        let at = self.at(node);
        let text = content(node);
        let kind = match node.tag_name().name() {
            "true" => Kind::Bool(true),
            "false" => Kind::Bool(false),
            "integer" | "real" => match number(text.trim()) {
                Some(n) => Kind::Number(n),
                None => Kind::Text(text),
            },
            "data" => Kind::Text(text.split_whitespace().collect()),
            "array" => {
                let items = elements(node).map(|item| self.property(item, depth + 1));
                Kind::List(items.collect::<Read<_>>()?)
            }
            "dict" => {
                let mut members = Vec::new();
                let mut key = None;
                for child in elements(node) {
                    match key.take() {
                        Some((name, at)) => {
                            let kind = self.property(child, depth + 1)?.kind;
                            members.push((name, Node { kind, at }));
                        }
                        None => key = Some((content(child), self.at(child))),
                    }
                }
                Kind::Map(members)
            }
            _ => Kind::Text(text),
        };
        Ok(Node { kind, at })
    }
}
