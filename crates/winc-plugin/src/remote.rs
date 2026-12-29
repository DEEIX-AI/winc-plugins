//! Run a script on the machine of a remote folder: an SSH host, a WSL distribution or a container.

use std::collections::HashMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// The longest wait for the `ssh -G` that reads the settings of the user.
const CONFIG_WAIT: Duration = Duration::from_secs(5);

/// `word` as one word of a POSIX shell or of fish. Backslashes stay outside single quotes
/// because fish treats `\'` and `\\` as escapes even inside single quotes.
pub fn quote(word: &str) -> String {
    let mut out = String::with_capacity(word.len() + 2);
    out.push('\'');
    for c in word.chars() {
        match c {
            '\'' => out.push_str(r#"'"'"'"#),
            '\\' => out.push_str(r#"'"\\"'"#),
            other => out.push(other),
        }
    }
    out.push('\'');
    out
}

/// The local command that runs the shell script `script` on `target`, the `host` of a remote
/// location. `None` when the host is not valid.
///
/// WSL starts in the home directory of the distribution, so it need not translate the plugin
/// path, and `--exec` does not start the shell of the user. In a container `sh` runs without a
/// login profile, which can replace the `PATH` of the image.
pub fn command(target: &str, script: &str) -> Option<Command> {
    let line = format!("exec sh -c {}", quote(script));
    let mut command;
    if let Some(distro) = target.strip_prefix("wsl=") {
        let login = format!(r#"exec "${{SHELL:-/bin/sh}}" -l -c {}"#, quote(&line));
        command = Command::new("wsl.exe");
        command
            .args(["~", "-d", distro, "--exec", "sh", "-c", &login])
            .env("WSL_UTF8", "1");
    } else if let Some(container) = target.strip_prefix("docker=") {
        if let Some((container, host)) = container.split_once('@') {
            let words = format!("{} sh -c {}", quote(container), quote(script));
            command = ssh(host, &format!("exec docker exec -i {words}"))?;
        } else {
            command = Command::new("docker");
            command.args(["exec", "-i", container, "sh", "-c", script]);
        }
    } else {
        command = ssh(target, &line)?;
    }
    hide_console(&mut command);
    Some(command)
}

/// `ssh` with the remote command `script` on `target`, started by the login shell of the user.
fn ssh(target: &str, script: &str) -> Option<Command> {
    let (host, port) = split_target(target);
    if !valid_host(&host) {
        return None;
    }
    let mut command = Command::new("ssh");
    command
        .args(["-T", "-o", "RemoteCommand=none", "-o", "BatchMode=yes"])
        .args(filled_options(target));
    if let Some(port) = port {
        command.arg("-p").arg(port.to_string());
    }
    command
        .arg("--")
        .arg(host)
        .arg(format!("$SHELL -l -c {}", quote(script)));
    Some(command)
}

/// The host and the port of a target such as `user@host:22`. An IPv6 address loses its
/// brackets.
fn split_target(target: &str) -> (String, Option<u16>) {
    let bracket = target.rfind(']').map_or(0, |at| at + 1);
    let (host, port) = match target[bracket..].split_once(':') {
        Some((rest, port)) => (&target[..bracket + rest.len()], port.parse().ok()),
        None => (target, None),
    };
    (host.replace(['[', ']'], ""), port)
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('-')
        && !host.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The options for `target` that the settings of the user leave unset, read with `ssh -G` once
/// for each target. These are a probe interval, a connect timeout and the control socket that
/// Winc keeps for its own connection, which is used when it exists.
fn filled_options(target: &str) -> Vec<String> {
    static KNOWN: Mutex<Option<HashMap<String, Vec<String>>>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(options) = known.get_or_insert_with(HashMap::new).get(target) {
        return options.clone();
    }
    let (host, port) = split_target(target);
    if !valid_host(&host) {
        return Vec::new();
    }
    let mut command = Command::new("ssh");
    if let Some(port) = port {
        command.arg("-p").arg(port.to_string());
    }
    command.arg("-G").arg("--").arg(&host);
    let mut options = Vec::new();
    if let Some(config) = output_within(&mut command, CONFIG_WAIT) {
        let value = |name: &str| {
            config.lines().find_map(|line| {
                let (key, value) = line.split_once(' ')?;
                key.eq_ignore_ascii_case(name).then_some(value.trim())
            })
        };
        if value("serveraliveinterval") == Some("0") {
            options.push("-o".to_owned());
            options.push("ServerAliveInterval=60".to_owned());
        }
        if matches!(value("connecttimeout"), Some("none" | "0" | "-1")) {
            options.push("-o".to_owned());
            options.push("ConnectTimeout=15".to_owned());
        }
        if value("controlmaster") == Some("false")
            && matches!(value("controlpath"), None | Some("none"))
            && let Some(path) = control_path()
        {
            options.extend(
                ["-o", "ControlMaster=no", "-o"]
                    .map(str::to_owned)
                    .into_iter()
                    .chain([format!("ControlPath={path}")]),
            );
        }
    }
    known
        .get_or_insert_with(HashMap::new)
        .insert(target.to_owned(), options.clone());
    options
}

/// The control socket pattern of the connection that Winc keeps open for a folder, when the
/// system supports sharing it.
fn control_path() -> Option<String> {
    if !cfg!(unix) {
        return None;
    }
    let dir = std::path::PathBuf::from(std::env::var_os("HOME")?).join(".ssh");
    let text = dir.to_str()?;
    // A socket address holds at most 104 bytes on the supported systems.
    (text.len() + 1 + 62 < 104 && dir.is_dir())
        .then(|| format!("{}/winc-%C", text.replace('%', "%%")))
}

/// Runs `command` and returns its output. `None` when it cannot run, fails or takes longer than
/// `wait`.
fn output_within(command: &mut Command, wait: Duration) -> Option<String> {
    hide_console(command);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut text = String::new();
        stdout.read_to_string(&mut text).map(|_| text)
    });
    let deadline = Instant::now() + wait;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let text = reader.join().ok()?.ok()?;
    status?.success().then_some(text)
}

fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}
