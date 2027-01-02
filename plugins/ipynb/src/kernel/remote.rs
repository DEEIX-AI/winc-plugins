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

/// 主机上查找到的内核以及根据 `winc.python` 项目设置推荐的默认内核。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub specs: BTreeMap<String, Spec>,
    pub preferred: Option<String>,
}

/// 将脚本中的 CRLF 规范化为 LF，避免 Windows 构建把 `\r\n` 编进发送给 POSIX shell 的脚本。
fn lf(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// 主机上的内核，以及与文件夹 `dir` 相关的 Python 环境。失败时返回原因。
pub fn find(host: &str, dir: &str) -> Result<Found, String> {
    let script = format!("d={}\n{}", quote(dir), lf(include_str!("find.sh")));
    let output = command(host, &script)
        .ok_or("invalid host")?
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let out = lf(&String::from_utf8_lossy(&output.stdout));
    let end = format!("\n{MARK}end\n");
    let Some((out, _)) = out.rsplit_once(&end) else {
        let err = lf(&String::from_utf8_lossy(&output.stderr));
        let last = err.lines().rev().find(|line| !line.trim().is_empty());
        return Err(last.unwrap_or("the host did not answer").trim().to_owned());
    };
    Ok(read(out))
}

fn read(out: &str) -> Found {
    let out = lf(out);
    let mut found = BTreeMap::new();
    let mut pythons = Vec::new();
    let mut prefer: Option<(String, String)> = None;
    for record in out.split(&format!("\n{MARK}")[..]).skip(1) {
        let mut parts = record.splitn(4, '\n');
        let kind = parts.next();
        if kind == Some("prefer") {
            if let (Some(python), Some(root)) = (parts.next(), parts.next()) {
                let root = root.lines().next().unwrap_or(root);
                if !python.is_empty() && !root.is_empty() {
                    prefer = Some((python.to_owned(), root.to_owned()));
                }
            }
            continue;
        }
        let (Some(name), Some(second), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if kind == Some("python") {
            if let Some((python, root)) = rest.split_once('\n') {
                pythons.push((
                    name.to_owned(),
                    second.to_owned(),
                    python.to_owned(),
                    root.to_owned(),
                ));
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
            .map_or(python.as_str(), |(folder, _)| folder);
        if roots.iter().any(|r| r == &root || r == folder) {
            continue;
        }
        let name = match hint.as_str() {
            spec::NATIVE_KERNEL if found.contains_key(&hint) => continue,
            spec::NATIVE_KERNEL => hint,
            _ => spec::free_name(&found, &spec::slug(&hint)),
        };
        roots.push(root);
        let mut spec = spec::python_spec(name.clone(), label, Path::new(&python));
        spec.interrupt_message = false;
        found.insert(name, spec);
    }
    let preferred = prefer.and_then(|(py, root)| {
        let py_folder = py.rsplit_once("/bin/").map(|(folder, _)| folder);
        found
            .values()
            .find(|spec| {
                let Some(argv0) = spec.argv.first() else {
                    return false;
                };
                if argv0 == &py {
                    return true;
                }
                let spec_root = argv0.rsplit_once("/bin/").map(|(folder, _)| folder);
                spec_root == Some(root.as_str()) || (py_folder.is_some() && spec_root == py_folder)
            })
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
        let program = lf(include_str!("remote.py"));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_sh_has_no_crlf() {
        assert!(!lf(include_str!("find.sh")).contains('\r'));
        assert!(!lf(include_str!("remote.py")).contains('\r'));
    }

    #[test]
    fn read_handles_crlf_and_prefers_winc_python_environment() {
        let sample = "\r\n@@WINC@@python\r\npython3\r\nPython 3 (ipykernel)\r\n/usr/bin/python3\r\n/usr\r\n\
@@WINC@@prefer\r\n/home/u/anaconda3/bin/python3\r\n/home/u/anaconda3\r\n\
@@WINC@@python\r\nwinc-selected\r\nPython 3 (winc.python)\r\n/home/u/anaconda3/bin/python3\r\n/home/u/anaconda3\r\n\
@@WINC@@spec\r\nconda-base\r\n/home/u/.local/share/jupyter/kernels/conda-base\r\n\
{\"argv\":[\"/home/u/anaconda3/bin/python\",\"-m\",\"ipykernel_launcher\",\"-f\",\"{connection_file}\"],\"display_name\":\"Python 3 (Anaconda base)\",\"language\":\"python\"}\r\n\
@@WINC@@spec\r\npython3\r\n/home/u/.local/share/jupyter/kernels/python3\r\n\
{\"argv\":[\"/usr/bin/python3\",\"-m\",\"ipykernel_launcher\",\"-f\",\"{connection_file}\"],\"display_name\":\"Python 3 (ipykernel)\",\"language\":\"python\"}\r\n";
        let found = read(sample);
        assert_eq!(found.preferred.as_deref(), Some("conda-base"));
        assert!(found.specs.contains_key("conda-base"));
        assert!(found.specs.contains_key("python3"));
        assert!(!found.specs.contains_key("py-winc-selected"));
    }

    #[test]
    fn read_adds_winc_selected_when_no_matching_kernelspec_exists() {
        let sample = "\n@@WINC@@prefer\n/home/u/myenv/bin/python\n/home/u/myenv\n\
@@WINC@@python\nwinc-selected\nPython 3 (winc.python)\n/home/u/myenv/bin/python\n/home/u/myenv\n";
        let found = read(sample);
        assert_eq!(found.preferred.as_deref(), Some("py-winc-selected"));
        assert_eq!(
            found.specs["py-winc-selected"].argv[0],
            "/home/u/myenv/bin/python"
        );
    }
}
