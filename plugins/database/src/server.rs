//! Addresses of database servers: from the text the user enters and from `.env` files.

use crate::db::{Database, Result};
use crate::{mysql, postgres};
use std::path::Path;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;
use url::Url;

/// How long connecting to a server may take.
pub const TIMEOUT: Duration = Duration::from_secs(15);
/// The files in the project folder searched for URLs. Later files are listed first.
const FILES: [&str; 2] = [".env", ".env.local"];
/// Bytes read of such a file.
const MAX_FILE: u64 = 1 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Postgres,
    Mysql,
}

/// Static defaults for a supported database server engine.
pub struct EngineSpec {
    pub kind: Kind,
    pub label: &'static str,
    pub default_port: u16,
    pub default_user: &'static str,
    pub default_db: &'static str,
}

/// Supported database engines in display order.
pub const ENGINES: &[EngineSpec] = &[
    EngineSpec {
        kind: Kind::Postgres,
        label: "PostgreSQL",
        default_port: 5432,
        default_user: "postgres",
        default_db: "postgres",
    },
    EngineSpec {
        kind: Kind::Mysql,
        label: "MySQL · MariaDB",
        default_port: 3306,
        default_user: "root",
        default_db: "",
    },
];

impl Kind {
    pub fn spec(self) -> &'static EngineSpec {
        ENGINES
            .iter()
            .find(|e| e.kind == self)
            .unwrap_or(&ENGINES[0])
    }
}

fn decode_component(raw: &str) -> String {
    let safe = raw.replace('+', "%2B");
    url::form_urlencoded::parse(format!("v={safe}").as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}
/// The reason when a server does not answer in time.
pub const SILENT: &str = "no answer from the server";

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
    /// The server at `text`, or `None` when it is not a URL of a supported server. The scheme
    /// can name a driver after a `+`. Without a host the server is on this computer.
    pub fn parse(text: &str) -> Option<Self> {
        let (scheme, rest) = text.trim().split_once("://")?;
        let scheme = scheme.to_ascii_lowercase();
        let kind = match scheme.split('+').next()? {
            "postgres" | "postgresql" | "postgis" => Kind::Postgres,
            "mysql" | "mysql2" | "mariadb" => Kind::Mysql,
            _ => return None,
        };
        let scheme = match kind {
            Kind::Postgres => "postgres",
            Kind::Mysql => "mysql",
        };
        let host = if rest.starts_with('/') {
            "localhost"
        } else {
            ""
        };
        // A password with an unescaped "/", "?" or "#" ends the host, which would then show it.
        let after = rest.split_once(['/', '?', '#']).map(|(_, after)| after);
        if after.is_some_and(|after| after.contains('@')) {
            return None;
        }
        let mut url = Url::parse(&format!("{scheme}://{host}{rest}")).ok()?;
        url.host_str().filter(|host| !host.is_empty())?;
        if kind == Kind::Postgres {
            // The parameters replace the parts before the path. The host can be a folder.
            for (name, value) in url.clone().query_pairs() {
                let escaped: String = url::form_urlencoded::byte_serialize(value.as_bytes())
                    .collect::<String>()
                    .replace('+', "%20");
                match name.as_ref() {
                    "host" => url.set_host(Some(&escaped)).ok()?,
                    "port" => url.set_port(Some(value.parse().ok()?)).ok()?,
                    "user" => url.set_username(&escaped).ok()?,
                    "password" => url.set_password(Some(&escaped)).ok()?,
                    _ => {}
                }
            }
        }
        Some(Self { kind, url })
    }

    /// Builds a server connection from structured form fields.
    pub fn from_parts(
        kind: Kind,
        host: &str,
        port: Option<u16>,
        user: &str,
        password: &str,
        database: &str,
    ) -> Option<Self> {
        let host = host.trim();
        if host.is_empty() || host.contains(['/', '?', '#', '@', ' ']) {
            return None;
        }
        let scheme = match kind {
            Kind::Postgres => "postgres",
            Kind::Mysql => "mysql",
        };
        let mut url = Url::parse(&format!("{scheme}://localhost")).ok()?;
        let formatted_host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        url.set_host(Some(&formatted_host)).ok()?;
        url.set_port(port).ok()?;
        let user = user.trim();
        if !user.is_empty() {
            let escaped: String = url::form_urlencoded::byte_serialize(user.as_bytes())
                .collect::<String>()
                .replace('+', "%20");
            url.set_username(&escaped).ok()?;
        }
        let db = database.trim().trim_start_matches('/');
        if !db.is_empty() {
            url.set_path(&format!("/{db}"));
        }
        Some(Self { kind, url }.with_password(password))
    }

    /// Extracts `(kind, host, port, user, database)` for populating structured form fields.
    pub fn parts(&self) -> (Kind, String, String, String, String) {
        let host = self
            .url
            .host_str()
            .unwrap_or("127.0.0.1")
            .trim_matches(['[', ']'])
            .to_owned();
        let port = self
            .url
            .port()
            .unwrap_or(self.kind.spec().default_port)
            .to_string();
        let user = decode_component(self.url.username());
        let db = self.url.path().trim_matches('/').to_owned();
        (self.kind, host, port, user, db)
    }

    /// The decoded password in the URL, if present.
    pub fn password(&self) -> Option<String> {
        self.url.password().map(decode_component)
    }

    /// The same server with `password`, unless it is empty.
    pub fn with_password(mut self, password: &str) -> Self {
        if !password.is_empty() {
            // The URL keeps an escape sequence as it is, so the "%" itself is escaped.
            let password = password.replace('%', "%25");
            let _ = self.url.set_password(Some(&password));
        }
        self
    }

    /// The URL without its password, safe to keep across disconnect/reconnect.
    pub fn without_password(&self) -> String {
        let mut url = self.url.clone();
        let _ = url.set_password(None);
        url.into()
    }

    pub fn has_password(&self) -> bool {
        self.url.password().is_some()
    }

    fn host(&self) -> String {
        let host = self.url.host_str().unwrap_or_default();
        match self.url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        }
    }

    /// The database name, if there is one, and the host.
    pub fn title(&self) -> String {
        match self.url.path().trim_matches('/') {
            "" => self.host(),
            name => format!("{name} · {}", self.host()),
        }
    }

    /// The address without the user, the password and the parameters.
    pub fn label(&self) -> String {
        let path = self.url.path().trim_end_matches('/');
        format!("{}://{}{path}", self.url.scheme(), self.host())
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
            Some("require" | "required" | "no-verify") => Tls::Require,
            Some("verify-ca" | "verify-full" | "verify-identity") => Tls::Verify,
            Some(other) => return Err(format!("unsupported sslmode {other}")),
        })
    }

    /// Connects within [`TIMEOUT`]. The drivers limit only parts of it.
    pub fn connect(&self) -> Result<Box<dyn Database>> {
        let server = self.clone();
        let (send, receive) = channel();
        thread::spawn(move || send.send(server.open()));
        (receive.recv_timeout(TIMEOUT)).unwrap_or_else(|_| Err(SILENT.into()))
    }

    fn open(&self) -> Result<Box<dyn Database>> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_parts_round_trips_and_strips_password_safely() {
        let server = Server::from_parts(
            Kind::Postgres,
            "127.0.0.1",
            Some(5432),
            "admin",
            "p@ss%word",
            "app_db",
        )
        .unwrap();
        assert_eq!(
            server.parts(),
            (
                Kind::Postgres,
                "127.0.0.1".to_owned(),
                "5432".to_owned(),
                "admin".to_owned(),
                "app_db".to_owned()
            )
        );
        assert_eq!(server.password().as_deref(), Some("p@ss%word"));
        let safe = server.without_password();
        assert!(!safe.contains("p@ss"));
        let restored = Server::parse(&safe).unwrap();
        assert_eq!(restored.parts(), server.parts());
        assert_eq!(restored.password(), None);
    }
}
