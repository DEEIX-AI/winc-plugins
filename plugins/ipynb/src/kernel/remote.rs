//! 主机上的内核：查找已安装的内核，以及通过一个 `ssh` 进程与内核通信。

use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::json;
use winc_plugin::remote::{command, quote};

use super::spec::{self, Spec};
use super::zmtp::Stream;

/// 主机的输出中，登录脚本的内容与这里的内容之间的标记。
const MARK: &str = "@@WINC@@";
const PING_INTERVAL: Duration = Duration::from_secs(60);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

const OPEN: u8 = 1;
const DATA: u8 = 2;
const CLOSE: u8 = 3;
const INTERRUPT: u8 = 4;
const PING: u8 = 5;

/// 主机上找到的内核，以及在 Python 插件中为 notebook 所在的项目选择的环境对应的内核名称。
#[derive(Debug, Default)]
pub struct Found {
    pub specs: BTreeMap<String, Spec>,
    pub preferred: Option<String>,
}

/// 主机上的内核，以及与文件夹 `dir` 相关的 Python 环境。失败时返回原因。
pub fn find(host: &str, dir: &str) -> Result<Found, String> {
    let script = format!("d={}\n{}", quote(dir), include_str!("find.sh"));
    let output = command(host, &script)
        .ok_or("invalid host")?
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let out = String::from_utf8_lossy(&output.stdout);
    let end = format!("\n{MARK}end\n");
    let Some((out, _)) = out.rsplit_once(&end) else {
        let err = String::from_utf8_lossy(&output.stderr);
        let last = err.lines().rev().find(|line| !line.trim().is_empty());
        return Err(last.unwrap_or("the host did not answer").trim().to_owned());
    };
    Ok(read(out))
}

fn read(out: &str) -> Found {
    let mut found = BTreeMap::new();
    let mut pythons = Vec::new();
    let mut chosen = None;
    for record in out.split(&format!("\n{MARK}")[..]).skip(1) {
        let mut parts = record.splitn(4, '\n');
        let kind = parts.next();
        if kind == Some("prefer") {
            chosen = parts.next().zip(parts.next());
            continue;
        }
        let (Some(name), Some(second), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if kind == Some("python") {
            if let Some((python, root)) = rest.split_once('\n') {
                pythons.push((name, second, python, root));
            }
        } else if spec::valid_name(&name.to_lowercase()) {
            let name = name.to_lowercase();
            if let Some(spec) = spec::parse(&name, Path::new(second), rest) {
                found.entry(name).or_insert(spec);
            }
        }
    }
    // 已有内核规范或已列出的环境不再重复列出。
    let mut roots: Vec<String> = found
        .values()
        .filter_map(|spec| Some(spec.argv[0].rsplit_once("/bin/")?.0.to_owned()))
        .collect();
    for (hint, label, python, root) in pythons {
        let folder = python
            .rsplit_once("/bin/")
            .map_or(python, |(folder, _)| folder);
        if roots.iter().any(|r| r == root || r == folder) {
            continue;
        }
        let name = match hint {
            spec::NATIVE_KERNEL if found.contains_key(hint) => continue,
            spec::NATIVE_KERNEL => hint.to_owned(),
            _ => spec::free_name(&found, &spec::slug(hint)),
        };
        roots.push(root.to_owned());
        let mut spec = spec::python_spec(name.clone(), label.to_owned(), Path::new(python));
        spec.interrupt_message = false;
        found.insert(name, spec);
    }
    let preferred = chosen.and_then(|(python, root)| {
        let folder = python.rsplit_once("/bin/")?.0;
        found
            .values()
            .filter(|spec| spec.language.eq_ignore_ascii_case("python"))
            .filter(|spec| {
                let own = spec.argv[0].rsplit_once("/bin/").map(|(own, _)| own);
                own == Some(root) || own == Some(folder)
            })
            .min_by_key(|spec| spec.argv[0] != *python)
            .map(|spec| spec.name.clone())
    });
    Found {
        specs: found,
        preferred,
    }
}

struct Shared {
    stdin: Mutex<Option<ChildStdin>>,
    /// 各连接在插件一侧的套接字，写入它的内容由通道的读取方收到。
    streams: Mutex<HashMap<u32, Stream>>,
    next: AtomicU32,
    ended: AtomicBool,
}

/// 与主机上启动内核的程序之间的连接。
#[derive(Clone)]
pub struct Relay(Arc<Shared>);

impl std::fmt::Debug for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Relay")
    }
}

impl Relay {
    /// 在主机的文件夹 `cwd` 中启动内核 `spec`。返回本机的 `ssh` 进程和连接。
    pub fn start(host: &str, cwd: &str, spec: &Spec, key: &str) -> io::Result<(Child, Self)> {
        let program = include_str!("remote.py");
        let own = Path::new(&spec.argv[0]);
        let is_python = own
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("python"));
        let first = if is_python {
            quote(&spec.argv[0])
        } else {
            String::new()
        };
        let script = format!(
            "for p in {first} python3 python; do command -v \"$p\" >/dev/null 2>&1 && \
             exec \"$p\" -I -c 'import sys; \
             exec(sys.stdin.buffer.read(int(sys.stdin.buffer.readline())))'; done\n\
             echo 'no Python on the host' >&2; exit 1"
        );
        let mut command = command(host, &script).ok_or_else(|| io::Error::other("invalid host"))?;
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        super::own_group(&mut command);
        let mut child = command.spawn()?;
        let mut stdin = child.stdin.take().expect("the input is piped");
        let stdout = child.stdout.take().expect("the output is piped");
        let env: HashMap<&String, &String> = spec.env.iter().map(|(k, v)| (k, v)).collect();
        let config = json!({
            "argv": spec.argv, "dir": spec.dir, "env": env, "cwd": cwd, "key": key, "name": spec.name,
        });
        let sent = write!(stdin, "{}\n{program}{config}\n", program.len());
        if let Err(e) = sent.and_then(|()| stdin.flush()) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        let relay = Self(Arc::new(Shared {
            stdin: Mutex::new(Some(stdin)),
            streams: Mutex::default(),
            next: AtomicU32::new(1),
            ended: AtomicBool::new(false),
        }));
        let reader = relay.clone();
        thread::spawn(move || {
            let _ = reader.receive(stdout);
            reader.end();
        });
        let pinger = relay.clone();
        thread::spawn(move || {
            while pinger.send(PING, 0, &[]) {
                thread::sleep(PING_INTERVAL);
            }
        });
        Ok((child, relay))
    }

    /// 发送一帧。返回连接是否还在。
    fn send(&self, kind: u8, id: u32, data: &[u8]) -> bool {
        let mut frame = vec![kind];
        frame.extend_from_slice(&id.to_be_bytes());
        frame.extend_from_slice(&(data.len() as u32).to_be_bytes());
        frame.extend_from_slice(data);
        let mut stdin = self.0.stdin.lock().unwrap_or_else(PoisonError::into_inner);
        stdin
            .as_mut()
            .is_some_and(|pipe| pipe.write_all(&frame).and_then(|()| pipe.flush()).is_ok())
    }

    /// 读取主机发来的帧，交给各连接。
    fn receive(&self, stdout: ChildStdout) -> io::Result<()> {
        let mut stdout = BufReader::new(stdout);
        let mut line = Vec::new();
        while line != format!("{MARK}\n").as_bytes() {
            line.clear();
            if stdout.read_until(b'\n', &mut line)? == 0 {
                return Ok(());
            }
        }
        loop {
            let mut head = [0; 9];
            stdout.read_exact(&mut head)?;
            let number =
                |at: usize| u32::from_be_bytes(head[at..at + 4].try_into().expect("four bytes"));
            let (id, size) = (number(1), number(5) as usize);
            let mut data = vec![0; size];
            stdout.read_exact(&mut data)?;
            let mut streams = self.streams();
            if head[0] == CLOSE {
                if let Some(stream) = streams.remove(&id) {
                    stream.close();
                }
            } else if let Some(mut stream) = streams.get(&id).and_then(|s| s.try_clone().ok()) {
                drop(streams);
                if stream.write_all(&data).is_err() {
                    stream.close();
                }
            }
        }
    }

    fn streams(&self) -> std::sync::MutexGuard<'_, HashMap<u32, Stream>> {
        self.0
            .streams
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// 连接到内核的第 `channel` 个通道。主机一侧在内核开始监听后才连上，这之前写入的内容会保留。
    pub fn connect(&self, channel: u8) -> io::Result<Stream> {
        let (near, far) = Stream::pair()?;
        far.set_write_timeout(Some(WRITE_TIMEOUT))?;
        let mut source = far.try_clone()?;
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        self.streams().insert(id, far);
        if self.has_ended() || !self.send(OPEN, id, &[channel]) {
            self.streams().remove(&id);
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let relay = self.clone();
        thread::spawn(move || {
            let mut data = vec![0; 65536];
            while let Ok(n @ 1..) = source.read(&mut data) {
                if !relay.send(DATA, id, &data[..n]) {
                    break;
                }
            }
            relay.streams().remove(&id);
            relay.send(CLOSE, id, &[]);
        });
        Ok(near)
    }

    pub fn interrupt(&self) -> bool {
        self.send(INTERRUPT, 0, &[])
    }

    pub fn has_ended(&self) -> bool {
        self.0.ended.load(Ordering::Relaxed)
    }

    /// 结束连接。主机上的程序随之结束内核。
    pub fn end(&self) {
        self.0.ended.store(true, Ordering::Relaxed);
        for (_, stream) in self.streams().drain() {
            stream.close();
        }
        // 写入方可能正占用管道，此时由进程的结束来关闭它。
        if let Ok(mut stdin) = self.0.stdin.try_lock() {
            stdin.take();
        }
    }
}

/// 主机上的文件所在的文件夹。
pub fn folder_of(path: &str) -> String {
    match path.rsplit_once('/') {
        None | Some(("", _)) => "/".to_owned(),
        Some((folder, _)) => folder.to_owned(),
    }
}
