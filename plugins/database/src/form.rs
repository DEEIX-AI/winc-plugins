//! Structured Navicat/TablePlus-style server connection screen with URL mode and workspace
//! auto-discovery.

use crate::db::clip;
use crate::link::{Link, column, error, muted, row};
use crate::server::{self, ENGINES, EngineSpec, Found, Server};
use serde_json::{Value, json};
use std::path::Path;

/// Servers listed from workspace `.env` files.
const MAX_FOUND: usize = 20;
/// Characters shown of an address.
const MAX_ADDRESS: usize = 120;

const MODE_PARAMS: usize = 0;
const MODE_URL: usize = 1;

pub struct Form {
    found: Vec<Found>,
    mode: usize,
    engine: usize,
    host: String,
    port: String,
    user: String,
    database: String,
    pub url: String,
    password: String,
    pub error: Option<String>,
    /// Incremented whenever programmatic fill updates fields so Winc replaces controlled values.
    revision: u64,
}

impl Default for Form {
    fn default() -> Self {
        let spec = &ENGINES[0];
        Self {
            found: Vec::new(),
            mode: MODE_PARAMS,
            engine: 0,
            host: "127.0.0.1".to_owned(),
            port: spec.default_port.to_string(),
            user: spec.default_user.to_owned(),
            database: spec.default_db.to_owned(),
            url: String::new(),
            password: String::new(),
            error: None,
            revision: 0,
        }
    }
}

impl Form {
    pub fn new(folder: Option<&Path>, url: String) -> Self {
        let mut form = Self {
            found: folder.map(server::find).unwrap_or_default(),
            ..Default::default()
        };
        if let Some(server) = Server::parse(&url) {
            form.apply_server(&server);
            form.url = url;
        } else if !url.is_empty() {
            form.mode = MODE_URL;
            form.url = url;
        }
        form
    }

    fn spec(&self) -> &'static EngineSpec {
        ENGINES.get(self.engine).unwrap_or(&ENGINES[0])
    }

    fn apply_server(&mut self, server: &Server) {
        let (kind, host, port, user, database) = server.parts();
        self.mode = MODE_PARAMS;
        self.engine = ENGINES.iter().position(|e| e.kind == kind).unwrap_or(0);
        self.host = host;
        self.port = port;
        self.user = user;
        self.database = database;
        if self.password.is_empty()
            && let Some(password) = server.password()
        {
            self.password = password;
        }
        self.url = server.without_password();
        self.revision += 1;
    }

    fn parse_port(&self) -> Option<Option<u16>> {
        match self.port.trim() {
            "" => Some(None),
            raw => raw.parse::<u16>().ok().filter(|p| *p > 0).map(Some),
        }
    }

    fn switch_mode(&mut self, next: usize) {
        if next == self.mode || next > MODE_URL {
            return;
        }
        if next == MODE_URL {
            if let Some(port) = self.parse_port()
                && let Some(server) = Server::from_parts(
                    self.spec().kind,
                    &self.host,
                    port,
                    &self.user,
                    "",
                    &self.database,
                )
            {
                self.url = server.without_password();
            }
        } else if let Some(server) = Server::parse(&self.url) {
            self.apply_server(&server);
        }
        self.mode = next;
        self.error = None;
        self.revision += 1;
    }

    fn switch_engine(&mut self, next: usize) {
        if next == self.engine || next >= ENGINES.len() {
            return;
        }
        let prev = self.spec();
        let target = &ENGINES[next];
        if self.port == prev.default_port.to_string() {
            self.port = target.default_port.to_string();
        }
        if self.user == prev.default_user {
            self.user = target.default_user.to_owned();
        }
        if self.database == prev.default_db {
            self.database = target.default_db.to_owned();
        }
        self.engine = next;
        self.error = None;
        self.revision += 1;
    }

    /// Renders a clean, card-less server connection form with scalable engine dropdown.
    pub fn render(&self, link: &Link) {
        let tr = |key| link.host.tr(key);
        let id = |name: &str| format!("{name}-{}", self.revision);
        let field = |label: &str, input: Value| column(4, json!([muted(label), input]));

        let switcher = json!({
            "type": "select",
            "kind": "buttons",
            "id": "mode",
            "options": [tr("mode.params"), tr("mode.url")],
            "value": self.mode
        });
        let mut head = vec![switcher];
        if self.mode == MODE_PARAMS {
            let engines: Vec<&str> = ENGINES.iter().map(|e| e.label).collect();
            head.push(json!({
                "type": "select",
                "id": "engine",
                "compact": true,
                "icon": "winc:database",
                "tooltip": tr("engine"),
                "options": engines,
                "value": self.engine
            }));
        }

        let form_body = if self.mode == MODE_URL {
            vec![
                field(
                    tr("address"),
                    json!({
                        "type": "input",
                        "id": id("url"),
                        "value": self.url,
                        "placeholder": tr("address.placeholder")
                    }),
                ),
                field(
                    tr("password"),
                    json!({
                        "type": "input",
                        "id": id("password"),
                        "kind": "password",
                        "value": self.password,
                        "placeholder": tr("optional")
                    }),
                ),
            ]
        } else {
            let spec = self.spec();
            let port_ph = spec.default_port.to_string();
            let db_ph = if spec.default_db.is_empty() {
                tr("optional")
            } else {
                spec.default_db
            };
            vec![
                row(
                    12,
                    json!([
                        field(
                            tr("host"),
                            json!({
                                "type": "input",
                                "id": id("host"),
                                "value": self.host,
                                "placeholder": "127.0.0.1"
                            }),
                        ),
                        field(
                            tr("port"),
                            json!({
                                "type": "input",
                                "id": id("port"),
                                "value": self.port,
                                "placeholder": port_ph
                            }),
                        ),
                    ]),
                ),
                row(
                    12,
                    json!([
                        field(
                            tr("user"),
                            json!({
                                "type": "input",
                                "id": id("user"),
                                "value": self.user,
                                "placeholder": spec.default_user
                            }),
                        ),
                        field(
                            tr("password"),
                            json!({
                                "type": "input",
                                "id": id("password"),
                                "kind": "password",
                                "value": self.password,
                                "placeholder": tr("optional")
                            }),
                        ),
                    ]),
                ),
                field(
                    tr("database"),
                    json!({
                        "type": "input",
                        "id": id("database"),
                        "value": self.database,
                        "placeholder": db_ph
                    }),
                ),
            ]
        };

        let mut list = Vec::new();
        for (i, found) in self.found.iter().enumerate().take(MAX_FOUND) {
            if i > 0 {
                list.push(json!({"type":"separator"}));
            }
            let label = clip(&found.server.label(), MAX_ADDRESS);
            let origin = clip(&format!("{} · {}", found.variable, found.file), MAX_ADDRESS);
            let text = column(2, json!([{"type":"text","text":label}, muted(&origin)]));
            list.push(json!({
                "type": "box",
                "id": format!("found-{i}"),
                "click": true,
                "activate": true,
                "children": [text]
            }));
        }

        link.render(false, |shown| {
            let mut nodes = vec![column(8, json!([row(8, json!(head)), shown.divider()]))];
            nodes.extend(form_body.iter().cloned());
            nodes.push(row(
                8,
                json!([
                    shown.status(link, ""),
                    {"type":"button","id":"connect","text":tr("connect"),"primary":true}
                ]),
            ));
            if let Some(err) = self.error.as_deref() {
                nodes.push(error(err));
            }
            if !list.is_empty() {
                nodes.push(json!({"type":"separator"}));
                nodes.push(column(
                    6,
                    json!([muted(tr("connect.found")), column(2, json!(list))]),
                ));
            }
            json!([column(12, json!(nodes))])
        });
    }

    fn build_server(&mut self, link: &Link) -> Option<Server> {
        if self.mode == MODE_URL {
            let server = Server::parse(&self.url).map(|s| s.with_password(&self.password));
            if server.is_none() {
                self.error = Some(link.host.tr("badurl").to_owned());
            }
            return server;
        }
        let Some(port) = self.parse_port() else {
            self.error = Some(link.host.tr("badhost").to_owned());
            return None;
        };
        let server = Server::from_parts(
            self.spec().kind,
            &self.host,
            port,
            &self.user,
            &self.password,
            &self.database,
        );
        match server {
            Some(server) => {
                self.url = server.without_password();
                Some(server)
            }
            None => {
                self.error = Some(link.host.tr("badhost").to_owned());
                None
            }
        }
    }

    /// Applies an event to the form. Returns `(server, remember_url)` when connecting.
    pub fn event(&mut self, link: &Link, method: &str, p: &Value) -> Option<(Server, bool)> {
        let id = p["id"].as_str().unwrap_or_default();
        if let Some(value) = p["value"].as_str() {
            let base = id.split('-').next().unwrap_or(id);
            match base {
                "host" => self.host = value.to_owned(),
                "port" => self.port = value.to_owned(),
                "user" => self.user = value.to_owned(),
                "database" => self.database = value.to_owned(),
                "url" => self.url = value.to_owned(),
                "password" => self.password = value.to_owned(),
                _ => {}
            }
        }
        match (method, id) {
            ("winc/change", "mode") => {
                if let Some(next) = p["value"].as_u64() {
                    self.switch_mode(next as usize);
                }
                None
            }
            ("winc/change", "engine") => {
                if let Some(next) = p["value"].as_u64() {
                    self.switch_engine(next as usize);
                }
                None
            }
            ("winc/submit", _) | ("winc/click", "connect") => {
                self.error = None;
                self.build_server(link).map(|s| (s, true))
            }
            ("winc/click", _) => {
                let index: usize = id.strip_prefix("found-")?.parse().ok()?;
                let server = self.found.get(index)?.server.clone();
                if server.has_password() {
                    return Some((server, false));
                }
                self.apply_server(&server);
                self.error = None;
                Some((server.with_password(&self.password), true))
            }
            _ => None,
        }
    }
}
