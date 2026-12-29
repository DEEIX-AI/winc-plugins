//! Writes the document as a file of another format beside its source.

use super::server::{Event, Process, allowed_root, root};
use super::*;
use crate::engine;
use crate::parts;
use std::path::PathBuf;
use std::sync::mpsc;
use winc_plugin::Cancel;

const FORMATS: [&str; 4] = ["pdf", "png", "svg", "html"];
const TIMEOUT: Duration = Duration::from_secs(120);
/// Largest part of a file in one message.
const CHUNK: usize = 512 << 10;
/// Winc opens a file only for a short time after the user chose something.
const OPEN: Duration = Duration::from_secs(4);

/// The worker's side. Sends the files in parts and returns the closing message.
pub fn write(mut spec: Value) -> Reply {
    let host = spec["remote"]["host"].clone();
    let (project, main) = view::project(&mut spec)?;
    let main = main.ok_or_else(invalid)?;
    let format = spec["format"].as_str().ok_or_else(invalid)?;
    let files = engine::export(&project, format)
        .map_err(|errors| view::compile_error(&host, errors, true))?;
    let digits = files.len().to_string().len();
    let names: Vec<PathBuf> = (1..=files.len())
        .map(|page| {
            let mut name = main.file_stem().unwrap_or_default().to_owned();
            if files.len() > 1 {
                name.push(format!("-{page:0digits$}"));
            }
            name.push(format!(".{format}"));
            main.with_file_name(name)
        })
        .collect();
    if names.iter().any(|name| view::used(name)) {
        return Err(RpcError::new(Fault::Failed.code(), "export.used"));
    }
    for (name, bytes) in names.iter().zip(files) {
        let mut parts = bytes.chunks(CHUNK).peekable();
        while let Some(part) = parts.next() {
            let last = parts.peek().is_none();
            let mut out = std::io::stdout().lock();
            let head = json!({"file":name,"last":last,"pixels":part.len()});
            wire::write(&mut out, &head)
                .and_then(|()| std::io::Write::write_all(&mut out, part))
                .and_then(|()| std::io::Write::flush(&mut out))
                .map_err(|_| failed())?;
        }
    }
    Ok(Value::Null)
}

pub struct Export {
    pub host: Host,
    pub spec: Value,
    pub folders: Vec<Value>,
    /// The path and the host of the source.
    pub file: Value,
}

impl Export {
    /// Asks for the format, writes the files and opens the first one.
    pub fn run(mut self) -> Result<(), RpcError> {
        let items = FORMATS.map(|format| json!({"label":format.to_uppercase()}));
        let pick = json!({"title":self.host.tr("export.title"),"items":items});
        let picked = self.request("winc/showPick", pick, Duration::from_secs(3600))?;
        let Some(format) = picked["index"]
            .as_u64()
            .and_then(|at| FORMATS.get(at as usize))
        else {
            return Ok(());
        };
        let chosen = Instant::now();
        let source = self.read(self.file.clone())?;
        if !source["text"].is_string() {
            return Err(RpcError::new(Fault::Failed.code(), "encoding"));
        }
        self.spec["text"] = source["text"].clone();
        self.spec["root"] = json!(root(&self.folders, &self.file));
        self.spec["path"] = self.file["path"].clone();
        self.spec["remote"] = self.file["remote"].clone();
        self.spec["format"] = json!(format);
        let files = self.convert(chosen + TIMEOUT)?;
        let first = files.first().ok_or_else(failed)?;
        if chosen.elapsed() < OPEN {
            self.host.notify("winc/openFile", self.place(first));
        } else {
            let name = first.file_name().unwrap_or_default().to_string_lossy();
            let message = format!("{} {name}", self.host.tr("export.done"));
            self.host
                .notify("winc/notify", json!({"message":message,"level":"info"}));
        }
        Ok(())
    }

    fn request(&self, method: &str, params: Value, timeout: Duration) -> Reply {
        self.host
            .request(method, params, timeout, &Cancel::default())
    }

    fn read(&self, mut file: Value) -> Reply {
        file["unsaved"] = json!(true);
        self.request("winc/readFile", file, TIMEOUT)
    }

    fn place(&self, path: &Path) -> Value {
        location(&self.file["remote"]["host"], Some(path))
    }

    /// Runs a worker of its own and writes the files it sends.
    fn convert(&self, deadline: Instant) -> Result<Vec<PathBuf>, RpcError> {
        let (tx, rx) = mpsc::sync_channel(2);
        let mut worker = Process::spawn(0, tx)?;
        worker.write(&json!({"method":EXPORT,"spec":self.spec}))?;
        let allowed = allowed_root(&self.folders, &self.file).ok_or_else(invalid)?;
        let mut files = vec![];
        let mut bytes = vec![];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(Event::Engine(_, message, part)) = rx.recv_timeout(left) else {
                return Err(RpcError::new(Fault::Failed.code(), "slow"));
            };
            let Some(mut message) = message else {
                return Err(if worker.exhausted() {
                    excessive()
                } else {
                    failed()
                });
            };
            if let Some(path) = message["read"].as_str() {
                let path = Path::new(path);
                let local = self.file["remote"].is_null();
                let answer = if parts::within_root(&allowed, path, local) {
                    self.read(self.place(path)).unwrap_or_else(
                        |error| json!({"error":error.to_value(&MESSAGES)["message"]}),
                    )
                } else {
                    json!({"error":"access denied"})
                };
                worker.write(&answer)?;
            } else if let Some(path) = message["file"].as_str() {
                bytes.extend(part);
                if message["last"] == true {
                    let path = PathBuf::from(path);
                    self.save(&path, &std::mem::take(&mut bytes))?;
                    files.push(path);
                }
            } else if message.get("error").is_some() {
                return Err(RpcError::from_value(message["error"].take()));
            } else {
                return Ok(files);
            }
        }
    }

    fn save(&self, path: &Path, bytes: &[u8]) -> Result<(), RpcError> {
        if self.file["remote"].is_null() {
            let write = std::fs::write(path, bytes);
            return write.map_err(|_| RpcError::new(Fault::Failed.code(), "export.write"));
        }
        if bytes.len() > FILE_LIMIT {
            return Err(RpcError::new(Fault::Limit.code(), "export.size"));
        }
        for (at, part) in bytes.chunks(CHUNK).enumerate() {
            let mut file = self.place(path);
            file["offset"] = json!(at * CHUNK);
            file["length"] = json!(bytes.len());
            file["base64"] = json!(wire::encode(part));
            self.request("winc/writeFile", file, TIMEOUT)?;
        }
        Ok(())
    }
}
