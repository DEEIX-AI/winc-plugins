//! The fields for the address of a server.

use crate::db::clip;
use crate::link::{Link, column, error, muted, row};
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

    /// Shows the fields on the left and the servers found on the right, or else examples.
    pub fn render(&self, link: &Link) {
        let tr = |key| link.host.tr(key);
        let card = |id: String, title: &str, about: &str| {
            let text = column(2, json!([{"type":"text","text":title}, muted(about)]));
            json!({"type":"box","id":id,"style":"card","click":true,"activate":true,
                "children":[text]})
        };
        let mut cards: Vec<Value> = (self.found.iter().enumerate().take(MAX_FOUND))
            .map(|(i, found)| {
                let label = clip(&found.server.label(), MAX_ADDRESS);
                let origin = clip(&format!("{} · {}", found.variable, found.file), MAX_ADDRESS);
                card(format!("found-{i}"), &label, &origin)
            })
            .collect();
        if cards.is_empty() {
            let examples = EXAMPLES.iter().enumerate();
            cards.extend(examples.map(|(i, (name, url))| card(format!("example-{i}"), name, url)));
        }
        link.render(true, |shown| {
            let mut fields = vec![
                json!({"type":"input","id":"url","value":self.url,"placeholder":tr("address")}),
                json!({"type":"input","id":"password","kind":"password","value":self.password,
                    "placeholder":tr("password")}),
                row(
                    8,
                    json!([
                        {"type":"button","id":"connect","text":tr("connect"),"primary":true},
                        shown.status(link, ""),
                    ]),
                ),
            ];
            fields.extend(self.error.as_deref().map(error));
            json!([row(
                24,
                json!([column(12, json!(fields)), column(8, json!(cards))])
            )])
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
