//! 内核通道需要的 ZeroMQ 线路协议部分：基于 Unix 套接字或 TCP 的 DEALER 或 SUB 类型客户端套接字，使
//! 用 NULL 机制。

use std::io::{self, Read, Write};
use std::net::TcpStream;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use super::remote::Relay;

/// 套接字连接的位置。
#[derive(Clone, Debug)]
pub enum Endpoint {
    #[cfg(unix)]
    Ipc(PathBuf),
    #[cfg_attr(unix, allow(dead_code))]
    Tcp(String),
    /// 主机上内核的一个通道。
    Remote(Relay, u8),
}

pub enum Stream {
    #[cfg(unix)]
    Unix(UnixStream),
    Tcp(TcpStream),
}

impl Stream {
    pub fn connect(endpoint: &Endpoint) -> io::Result<Self> {
        match endpoint {
            #[cfg(unix)]
            Endpoint::Ipc(path) => Ok(Self::Unix(UnixStream::connect(path)?)),
            Endpoint::Tcp(addr) => {
                let stream = TcpStream::connect(addr)?;
                stream.set_nodelay(true)?;
                Ok(Self::Tcp(stream))
            }
            Endpoint::Remote(relay, channel) => relay.connect(*channel),
        }
    }

    /// 互相连接的一对套接字。
    pub fn pair() -> io::Result<(Self, Self)> {
        #[cfg(unix)]
        {
            let (a, b) = UnixStream::pair()?;
            Ok((Self::Unix(a), Self::Unix(b)))
        }
        #[cfg(not(unix))]
        {
            let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
            let a = TcpStream::connect(listener.local_addr()?)?;
            loop {
                let (b, from) = listener.accept()?;
                if from == a.local_addr()? {
                    a.set_nodelay(true)?;
                    b.set_nodelay(true)?;
                    return Ok((Self::Tcp(a), Self::Tcp(b)));
                }
            }
        }
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(match self {
            #[cfg(unix)]
            Self::Unix(s) => Self::Unix(s.try_clone()?),
            Self::Tcp(s) => Self::Tcp(s.try_clone()?),
        })
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.set_read_timeout(timeout),
            Self::Tcp(s) => s.set_read_timeout(timeout),
        }
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.set_write_timeout(timeout),
            Self::Tcp(s) => s.set_write_timeout(timeout),
        }
    }

    /// 结束连接，唤醒正在等待它的读取方。
    pub fn close(&self) {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => drop(s.shutdown(std::net::Shutdown::Both)),
            Self::Tcp(s) => drop(s.shutdown(std::net::Shutdown::Both)),
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.read(buf),
            Self::Tcp(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.write(buf),
            Self::Tcp(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.flush(),
            Self::Tcp(s) => s.flush(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dealer,
    Sub,
}

const MORE: u8 = 1;
const LONG: u8 = 2;
const COMMAND: u8 = 4;

fn greeting() -> [u8; 64] {
    let mut g = [0u8; 64];
    g[0] = 0xff;
    g[8] = 1;
    g[9] = 0x7f;
    g[10] = 3;
    g[11] = 0;
    g[12..16].copy_from_slice(b"NULL");
    g
}

fn frame(flags: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 9);
    if body.len() < 256 {
        out.push(flags);
        out.push(body.len() as u8);
    } else {
        out.push(flags | LONG);
        out.extend_from_slice(&(body.len() as u64).to_be_bytes());
    }
    out.extend_from_slice(body);
    out
}

fn ready(kind: Kind, identity: &[u8]) -> Vec<u8> {
    let mut body = vec![5];
    body.extend_from_slice(b"READY");
    let socket = match kind {
        Kind::Dealer => &b"DEALER"[..],
        Kind::Sub => &b"SUB"[..],
    };
    let mut property = |name: &[u8], value: &[u8]| {
        body.push(name.len() as u8);
        body.extend_from_slice(name);
        body.extend_from_slice(&(value.len() as u32).to_be_bytes());
        body.extend_from_slice(value);
    };
    property(b"Socket-Type", socket);
    if kind == Kind::Dealer {
        property(b"Identity", identity);
    }
    frame(COMMAND, &body)
}

/// 一条消息所有帧的字节数上限。
const MAX_MESSAGE_BYTES: u64 = 64 << 20;

/// 握手期间 READY 帧的字节数上限。
const MAX_READY_BYTES: u64 = 64 << 10;

/// 一条消息的帧数上限。
const MAX_MESSAGE_FRAMES: usize = 4096;

/// 读取消息时允许连续跳过的命令帧上限。
const MAX_SKIPPED_COMMANDS: usize = 64;

/// 读取一帧，帧体超过 `max` 字节时报错。返回后面是否还有帧、它是否为命令和帧体。
fn read_frame(stream: &mut impl Read, max: u64) -> io::Result<(bool, bool, Vec<u8>)> {
    let mut flags = [0u8; 1];
    stream.read_exact(&mut flags)?;
    let flags = flags[0];
    let size = if flags & LONG != 0 {
        let mut n = [0u8; 8];
        stream.read_exact(&mut n)?;
        u64::from_be_bytes(n)
    } else {
        let mut n = [0u8; 1];
        stream.read_exact(&mut n)?;
        u64::from(n[0])
    };
    if size > max {
        return Err(io::Error::other("frame too large"));
    }
    let size_usize = usize::try_from(size).map_err(|_| io::Error::other("frame too large"))?;
    let mut body = Vec::with_capacity(size_usize.min(64 << 10));
    let mut remaining = size;
    let mut chunk = [0u8; 8192];
    while remaining > 0 {
        let want = (remaining as usize).min(chunk.len());
        let n = match stream.read(&mut chunk[..want]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "unexpected eof while reading frame",
                ));
            }
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        body.extend_from_slice(&chunk[..n]);
        remaining -= n as u64;
    }
    Ok((flags & MORE != 0, flags & COMMAND != 0, body))
}

/// 作为连接方交换问候并完成握手。SUB 套接字订阅所有内容。
pub fn handshake(
    stream: &mut Stream,
    kind: Kind,
    identity: &[u8],
    timeout: Duration,
) -> io::Result<()> {
    let timeout = timeout.max(Duration::from_millis(1));
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.write_all(&greeting())?;
    let mut peer = [0u8; 64];
    stream.read_exact(&mut peer)?;
    if peer[0] != 0xff || peer[9] != 0x7f || peer[10] < 3 {
        return Err(io::Error::other("not a ZeroMQ peer"));
    }
    stream.write_all(&ready(kind, identity))?;
    let (_, command, body) = read_frame(stream, MAX_READY_BYTES)?;
    if !command || !body.starts_with(b"\x05READY") {
        return Err(io::Error::other("the peer did not answer READY"));
    }
    if kind == Kind::Sub {
        stream.write_all(&frame(0, &[1]))?;
    }
    stream.flush()
}

/// 读取一条消息，即直到没有后续帧的那一帧为止的所有帧。消息之间的命令会被跳过。帧数或总字节数超过
/// 上限时报错。
pub fn read_message(stream: &mut impl Read) -> io::Result<Vec<Vec<u8>>> {
    let mut frames: Vec<Vec<u8>> = Vec::new();
    let mut total = 0u64;
    let mut skipped_commands = 0usize;
    loop {
        let (more, command, body) = read_frame(stream, MAX_MESSAGE_BYTES - total)?;
        if command {
            skipped_commands += 1;
            if skipped_commands > MAX_SKIPPED_COMMANDS {
                return Err(io::Error::other("too many command frames"));
            }
            continue;
        }
        skipped_commands = 0;
        total += body.len() as u64;
        frames.push(body);
        if more && frames.len() >= MAX_MESSAGE_FRAMES {
            return Err(io::Error::other("too many frames"));
        }
        if !more {
            return Ok(frames);
        }
    }
}

/// 一次写入完整的一条消息。
pub fn write_message(stream: &mut impl Write, frames: &[Vec<u8>]) -> io::Result<()> {
    let mut out = Vec::new();
    for (i, body) in frames.iter().enumerate() {
        out.extend_from_slice(&frame(if i + 1 < frames.len() { MORE } else { 0 }, body));
    }
    stream.write_all(&out)?;
    stream.flush()
}

/// Unix 套接字端点的文件，在内核退出后删除。
pub fn socket_path(endpoint: &Endpoint) -> Option<PathBuf> {
    match endpoint {
        #[cfg(unix)]
        Endpoint::Ipc(path) => Some(path.clone()),
        Endpoint::Tcp(_) | Endpoint::Remote(..) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_through_frames() {
        let frames = vec![b"a".to_vec(), vec![7; 300], Vec::new()];
        let mut bytes = Vec::new();
        write_message(&mut bytes, &frames).unwrap();
        assert_eq!(read_message(&mut &bytes[..]).unwrap(), frames);
        let many = vec![Vec::new(); MAX_MESSAGE_FRAMES + 1];
        let mut bytes = Vec::new();
        write_message(&mut bytes, &many).unwrap();
        assert!(read_message(&mut &bytes[..]).is_err());
        let mut bytes = Vec::new();
        write_message(&mut bytes, &many[1..]).unwrap();
        assert_eq!(
            read_message(&mut &bytes[..]).unwrap().len(),
            MAX_MESSAGE_FRAMES
        );
    }
}
