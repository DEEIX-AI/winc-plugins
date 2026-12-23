//! Addresses of database servers: from the text the user enters and from `.env` files.

use crate::db::{Database, Result};
use crate::{mysql, postgres};
use std::path::Path;
use std::time::Duration;
use url::Url;

/// How long connecting to a server may take.
pub const TIMEOUT: Duration = Duration::from_secs(15);
/// The files in the project folder searched for URLs. Later files are listed first.
const FILES: [&str; 2] = [".env", ".env.local"];
/// Bytes read of such a file.
const MAX_FILE: u64 = 1 << 20;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Postgres,
    Mysql,
}

/// How a connection is encrypted.
#[derive(Clone, Copy, PartialEq)]
pub enum Tls {
    Off,
    /// With TLS if the server has it. The certificate is not checked.
    Prefer,
    /// Only with TLS. The certificate is not checked.
    Require,
    /// Only with TLS and a valid certificate for the host.
    Verify,
}

#[derive(Clone)]
pub struct Server {
    kind: Kind,
    url: Url,
}

impl Server {
    /// The server at `text`, or `None` when it is not a URL of a supported server.
    pub fn parse(text: &str) -> Option<Self> {
        let (scheme, rest) = text.trim().split_once("://")?;
        let kind = match scheme.to_ascii_lowercase().as_str() {
            "postgres" | "postgresql" => Kind::Postgres,
            "mysql" | "mariadb" => Kind::Mysql,
            _ => return None,
        };
        let scheme = match kind {
            Kind::Postgres => "postgres",
            Kind::Mysql => "mysql",
        };
        let url = Url::parse(&format!("{scheme}://{rest}")).ok()?;
        url.host_str().filter(|host| !host.is_empty())?;
        Some(Self { kind, url })
    }

    /// The same server with `password`, unless it is empty.
    pub fn with_password(mut self, password: &str) -> Self {
        if !password.is_empty() {
            let _ = self.url.set_password(Some(password));
        }
        self
    }

    /// The database name, or the host without one.
    pub fn title(&self) -> &str {
        match self.url.path().trim_matches('/') {
            "" => self.url.host_str().unwrap_or_default(),
            name => name,
        }
    }

    /// The address without the user, the password and the parameters.
    pub fn label(&self) -> String {
        let host = self.url.host_str().unwrap_or_default();
        let port = (self.url.port()).map_or_else(String::new, |port| format!(":{port}"));
        let path = self.url.path().trim_end_matches('/');
        format!("{}://{host}{port}{path}", self.url.scheme())
    }

    /// The URL with only the parameters in `keep`.
    pub fn url(&self, keep: &[&str]) -> String {
        let mut url = self.url.clone();
        let kept: Vec<(String, String)> = (self.url.query_pairs())
            .filter(|(name, _)| keep.contains(&name.as_ref()))
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();
        url.set_query(None);
        if !kept.is_empty() {
            // The PostgreSQL driver does not read "+" as a space.
            let mut query = url::form_urlencoded::Serializer::new(String::new());
            query.extend_pairs(kept);
            url.set_query(Some(&query.finish().replace('+', "%20")));
        }
        url.into()
    }

    /// The encryption the URL asks for.
    pub fn tls(&self) -> Result<Tls> {
        let names = ["sslmode", "ssl-mode", "ssl_mode"];
        let mode = (self.url.query_pairs())
            .find(|(name, _)| names.contains(&name.to_ascii_lowercase().as_str()))
            .map(|(_, value)| value.to_ascii_lowercase().replace('_', "-"));
        Ok(match mode.as_deref() {
            Some("disable" | "disabled") => Tls::Off,
            None | Some("allow" | "prefer" | "preferred") => Tls::Prefer,
            Some("require" | "required") => Tls::Require,
            Some("verify-ca" | "verify-full" | "verify-identity") => Tls::Verify,
            Some(other) => return Err(format!("unsupported sslmode {other}")),
        })
    }

    pub fn connect(&self) -> Result<Box<dyn Database>> {
        Ok(match self.kind {
            Kind::Postgres => Box::new(postgres::Db::connect(self)?),
            Kind::Mysql => Box::new(mysql::Db::connect(self)?),
        })
    }
}

/// A server found in a file: the variable, the file name and the address.
pub struct Found {
    pub variable: String,
    pub file: &'static str,
    pub server: Server,
}

/// The servers in the `.env` files of `folder`.
pub fn find(folder: &Path) -> Vec<Found> {
    let mut found = Vec::new();
    for file in FILES.into_iter().rev() {
        let mut text = String::new();
        let read = std::fs::File::open(folder.join(file)).and_then(|f| {
            std::io::Read::read_to_string(&mut std::io::Read::take(f, MAX_FILE), &mut text)
        });
        if read.is_ok() {
            found.extend(text.lines().filter_map(|line| {
                let (variable, server) = assignment(line)?;
                Some(Found {
                    variable: variable.to_owned(),
                    file,
                    server,
                })
            }));
        }
    }
    found
}

/// The variable and server of a line such as `export NAME="postgres://host/db"`.
fn assignment(line: &str) -> Option<(&str, Server)> {
    let line = line.trim();
    let (name, value) = line
        .strip_prefix("export ")
        .unwrap_or(line)
        .split_once('=')?;
    let value = value.trim();
    let value = match value.chars().next() {
        Some(q @ ('"' | '\'')) => value[1..].split(q).next()?,
        _ => value.split(" #").next()?,
    };
    let name = name.trim();
    if name.starts_with('#') || value.contains("${") {
        return None;
    }
    Some((name, Server::parse(value)?))
}
