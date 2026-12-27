//! The fields for the address of a server.

use crate::db::clip;
use crate::link::{Link, column, error, row};
use crate::server::{self, Found, Server};
use serde_json::{Value, json};
use std::path::Path;

/// Servers listed from files.
const MAX_FOUND: usize = 20;
/// Addresses that a click puts into the first field.
const EXAMPLES: [(&str, &str); 2] = [
    ("PostgreSQL", "postgres://postgres@localhost:5432/postgres"),
    ("MySQL · MariaDB", "mysql://root@localhost:3306"),
];
/// Characters shown of an address.
const MAX_ADDRESS: usize = 120;

#[derive(Default)]
pub struct Form {
    found: Vec<Found>,
    pub url: String,
    password: String,
    pub error: Option<String>,
}

impl Form {
    pub fn new(folder: Option<&Path>, url: String) -> Self {
        Self {
            found: folder.map(server::find).unwrap_or_default(),
            url,
            ..Default::default()
        }
    }

    /// Minimalist Winc-native server connection screen: compact 2-row form above single-row entries.
    pub fn render(&self, link: &Link) {
        let tr = |key| link.host.tr(key);
        let item = |id: String, title: &str, about: &str| {
            let line = row(
                12,
                json!([
                    {"type":"text","text":title},
                    column(0, json!([])),
                    {"type":"text","muted":true,"mono":true,"text":about},
                ]),
            );
            json!({"type":"box","id":id,"click":true,"activate":true,"children":[line]})
        };
        let mut entries: Vec<Value> = if !self.found.is_empty() {
            (self.found.iter().enumerate().take(MAX_FOUND))
                .map(|(i, found)| {
                    let label = clip(&found.server.label(), MAX_ADDRESS);
                    let origin = clip(&format!("{} · {}", found.variable, found.file), MAX_ADDRESS);
                    item(format!("found-{i}"), &label, &origin)
                })
                .collect()
        } else {
            EXAMPLES
                .iter()
                .enumerate()
                .map(|(i, (name, url))| item(format!("example-{i}"), name, url))
                .collect()
        };
        let mut list = Vec::new();
        for (i, entry) in entries.drain(..).enumerate() {
            if i > 0 {
                list.push(json!({"type":"separator"}));
            }
            list.push(entry);
        }
        link.render(false, |shown| {
            let password = json!({
                "type": "input",
                "id": "password",
                "kind": "password",
                "value": self.password,
                "placeholder": tr("password")
            });
            let mut nodes = vec![
                json!({
                    "type": "input",
                    "id": "url",
                    "value": self.url,
                    "placeholder": tr("address.placeholder")
                }),
                row(
                    8,
                    json!([
                        column(0, json!([password])),
                        shown.status(link, ""),
                        {"type":"button","id":"connect","text":tr("connect"),"primary":true}
                    ]),
                ),
            ];
            if let Some(err) = self.error.as_deref() {
                nodes.push(error(err));
            }
            nodes.push(shown.divider());
            if !list.is_empty() {
                nodes.push(column(2, json!(list)));
            }
            json!([column(10, json!(nodes))])
        });
    }

    /// Puts `url` into the first field.
    fn fill(&mut self, link: &Link, url: &str) {
        self.url = url.to_owned();
        link.send("winc/setInput", json!({"id":"url","value":url}));
    }

    /// Applies an event to the form. The server to connect to and whether it was typed, if the
    /// event asks for one.
    pub fn event(&mut self, link: &Link, method: &str, p: &Value) -> Option<(Server, bool)> {
        let id = p["id"].as_str().unwrap_or_default();
        if let Some(value) = p["value"].as_str() {
            match id {
                "url" => self.url = value.to_owned(),
                "password" => self.password = value.to_owned(),
                _ => {}
            }
        }
        match (method, id) {
            ("winc/submit", _) | ("winc/click", "connect") => {
                let server = Server::parse(&self.url);
                if server.is_none() {
                    self.error = Some(link.host.tr("badurl").to_owned());
                }
                server.map(|s| (s.with_password(&self.password), true))
            }
            ("winc/click", _) => {
                if let Some(index) = id.strip_prefix("example-") {
                    let (_, url) = EXAMPLES.get(index.parse::<usize>().ok()?)?;
                    self.fill(link, url);
                    return None;
                }
                let index: usize = id.strip_prefix("found-")?.parse().ok()?;
                let server = self.found.get(index)?.server.clone();
                if server.has_password() {
                    return Some((server, false));
                }
                // The address stays in the field, so a missing password can be added.
                self.fill(link, server.address());
                Some((server.with_password(&self.password), true))
            }
            _ => None,
        }
    }
}
