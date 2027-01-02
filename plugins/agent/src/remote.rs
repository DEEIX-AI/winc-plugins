//! Run agents and manage their files on SSH hosts, in WSL distributions and in Docker containers.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::acp::Launch;
use crate::agents::{self, Adapter, AgentInfo};
use crate::state::{Ctx, Settings};
use crate::text::*;

/// The cache folder for agents on the host, relative to its home folder.
const CACHE: &str = ".cache/winc-agent/agents";
/// The line before the output of a script and between the sections of the check of an npm install.
const MARK: &str = "@@WINC@@";
/// The longest wait for the `ssh -G` that reads the settings of the user.
const CONFIG_WAIT: Duration = Duration::from_secs(5);
/// The longest wait for the `PATH` of the interactive shell, with the time to connect.
const PATH_WAIT: Duration = Duration::from_secs(10);
/// The `PATH` that the interactive login shell of an SSH host had when an agent last started there.
static PATHS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
/// The exit codes of the install scripts.
const NO_HASH: i32 = 11;
const BAD_SUM: i32 = 12;
const NO_CURL: i32 = 13;
const NO_SUM: i32 = 14;
const NO_NPM: i32 = 16;
/// The exit code of `ssh` when it fails itself.
const SSH_FAILED: i32 = 255;

/// `word` as one word of a POSIX shell or of fish. Backslashes stay outside single quotes
/// because fish treats `\'` and `\\` as escapes even inside single quotes.
pub fn sq(word: &str) -> String {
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

/// The local folder where remote terminals start.
pub fn local_dir() -> String {
    std::env::current_dir()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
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

/// Runs `command` and returns its output. `None` when it cannot run, fails or takes longer than
/// `wait`.
pub fn output_within(command: &mut Command, wait: Duration) -> Option<String> {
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

pub fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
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

/// The local program and its arguments that run `script` on `target`.
///
/// WSL starts in the home directory of the distribution, so it need not translate the plugin
/// path, and `--exec` does not start the shell of the user. In a container `sh` runs without a
/// login profile, which can replace the `PATH` of the image.
///
/// On an SSH host the script gets the `PATH` of [`read_path`], when there is one.
fn invocation(target: &str, tty: bool, script: &str) -> (&'static str, Vec<String>) {
    let paths = PATHS.lock().unwrap_or_else(PoisonError::into_inner);
    let path = paths.get(target).cloned();
    drop(paths);
    let script = &match path {
        Some(path) => format!("export PATH={}\n{script}", sq(&path)),
        None => script.to_owned(),
    };
    let command = format!("exec sh -c {}", sq(script));
    if let Some(distro) = target.strip_prefix("wsl=") {
        let login = format!(r#"exec "${{SHELL:-/bin/sh}}" -l -c {}"#, sq(&command));
        let args = ["~", "-d", distro, "--exec", "sh", "-c", &login];
        ("wsl.exe", args.into_iter().map(str::to_owned).collect())
    } else if let Some(container) = target.strip_prefix("docker=") {
        let flags = if tty { "-it" } else { "-i" };
        if let Some((container, host)) = container.split_once('@') {
            let words = format!("{} sh -c {}", sq(container), sq(script));
            let command = format!("exec docker exec {flags} {words}");
            return ("ssh", ssh_args(host, tty, "-l", &command));
        }
        let args = ["exec", flags, container, "sh", "-c", script];
        ("docker", args.into_iter().map(str::to_owned).collect())
    } else {
        ("ssh", ssh_args(target, tty, "-l", &command))
    }
}

/// Reads the `PATH` of the interactive login shell of an SSH host, which also has the folders that
/// startup files such as `~/.bashrc` add for interactive shells only. The shell of the login is
/// asked alone, so that a startup file which prints text or starts another program cannot disturb
/// the agent. Without an answer the scripts keep the `PATH` of the login shell.
fn read_path(target: &str) {
    if target.starts_with("wsl=") || target.starts_with("docker=") {
        return;
    }
    let script = format!("echo '{MARK}'; printenv PATH");
    let mut command = Command::new("ssh");
    command.args(ssh_args(target, false, "-l -i", &script));
    let path = output_within(&mut command, PATH_WAIT).and_then(|out| {
        let (_, path) = out.split_once(&format!("{MARK}\n"))?;
        let path = path.lines().next().filter(|path| !path.is_empty());
        path.map(str::to_owned)
    });
    let mut paths = PATHS.lock().unwrap_or_else(PoisonError::into_inner);
    match path {
        Some(path) => paths.insert(target.to_owned(), path),
        None => paths.remove(target),
    };
}

/// The arguments of `ssh` that run the remote command `script` on `target` in the shell of the
/// user with the options `flags`.
fn ssh_args(target: &str, tty: bool, flags: &str, script: &str) -> Vec<String> {
    let (host, port) = split_target(target);
    let mut args = vec![
        if tty { "-t" } else { "-T" }.to_owned(),
        "-o".to_owned(),
        "RemoteCommand=none".to_owned(),
        "-o".to_owned(),
        "BatchMode=yes".to_owned(),
    ];
    args.extend(filled_options(target));
    if let Some(port) = port {
        args.push("-p".to_owned());
        args.push(port.to_string());
    }
    args.push("--".to_owned());
    args.push(host);
    args.push(format!("$SHELL {flags} -c {}", sq(script)));
    args
}

fn valid_name(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The end of the script that runs an agent, whose command line is in `$@`. The input goes through
/// a pipe, so that the script notices when the connection ends. An agent that is still running a
/// while later ends together with the programs it started.
const RUN: &str = r#"d=$(mktemp -d) && mkfifo "$d/in" || exec "$@"
exec 3<&0
{ rm -rf "$d"; cat <&3; exec >&-; sleep 5; trap '' TERM; kill -TERM 0; sleep 2; kill -KILL 0; } >"$d/in" 2>/dev/null &
w=$!
"$@" <"$d/in" 3<&-
code=$?
kill "$w" 2>/dev/null
exit "$code""#;

/// The launch of the agent `launch` in the folder `dir` of `target`. The variables are not
/// part of the command line. The remote script reads their values from the first lines of the
/// standard input. The empty line ends what the login profile may have printed without a line end.
pub fn wrap(target: &str, dir: &str, launch: &Launch) -> Launch {
    let mut script = format!("echo; cd {} && ", sq(dir));
    let mut input = String::new();
    let sent = launch
        .env
        .iter()
        .filter(|(name, value)| valid_name(name) && !value.contains(['\n', '\r']));
    for (at, (name, value)) in sent.enumerate() {
        script.push_str(&format!(
            "IFS= read -r V{at} && export {name}=\"$V{at}\" && "
        ));
        input.push_str(value);
        input.push('\n');
    }
    let words: Vec<String> = std::iter::once(&launch.program)
        .chain(&launch.args)
        .map(|word| sq(word))
        .collect();
    script.push_str(&format!("set -- {} || exit\n{RUN}", words.join(" ")));
    let (program, args) = invocation(target, false, &script);
    Launch {
        program: program.to_owned(),
        args,
        env: Vec::new(),
        input,
    }
}

/// The script that changes into `dir`, sets `env` and runs `command`.
fn terminal_script(dir: &str, env: &[(String, String)], command: &str) -> String {
    let mut script = format!("cd {} && exec ", sq(dir));
    let assigned: Vec<String> = env
        .iter()
        .filter(|(name, _)| valid_name(name))
        .map(|(name, value)| format!("{name}={}", sq(value)))
        .collect();
    if !assigned.is_empty() {
        script.push_str(&format!("env {} ", assigned.join(" ")));
    }
    script.push_str(command);
    script
}

/// The program and arguments of a local terminal that runs the shell command line `command` in
/// the folder `dir` of `target`.
pub fn terminal_argv(
    target: &str,
    dir: &str,
    command: &str,
    env: &[(String, String)],
) -> Vec<String> {
    words_argv(
        target,
        dir,
        &["sh".into(), "-c".into(), command.into()],
        env,
    )
}

/// The program and arguments of a local terminal that runs the program `words` in the folder
/// `dir` of `target`.
pub fn words_argv(
    target: &str,
    dir: &str,
    words: &[String],
    env: &[(String, String)],
) -> Vec<String> {
    let line: Vec<String> = words.iter().map(|word| sq(word)).collect();
    let script = terminal_script(dir, env, &line.join(" "));
    let (program, args) = invocation(target, true, &script);
    std::iter::once(program.to_owned()).chain(args).collect()
}

/// How a remote script ended.
struct Ended {
    code: i32,
    out: String,
    err: String,
}

/// Starts the script on `target` with pipes for its input and output. The login profile can print
/// text before the script starts.
pub fn start(target: &str, script: &str) -> io::Result<Child> {
    let (program, args) = invocation(target, false, script);
    let mut command = Command::new(program);
    hide_console(&mut command);
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

/// Runs the script on `target` and waits for it. What the login profile prints before the script
/// starts is left out of the output.
fn exec(target: &str, script: &str) -> Result<Ended, String> {
    let (host, _) = split_target(target);
    if !valid_host(&host) {
        return Err("Invalid SSH host.".to_owned());
    }
    let (program, args) = invocation(target, false, &format!("echo '{MARK}'; {script}"));
    let mut command = Command::new(program);
    hide_console(&mut command);
    if program == "wsl.exe" {
        command.env("WSL_UTF8", "1");
    }
    let output = command
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    let out = String::from_utf8_lossy(&output.stdout);
    let printed = out.split_once(&format!("{MARK}\n"));
    // WSL and Docker have no exit code of their own for a script that did not start, and WSL can
    // report the error on stdout.
    let ssh = program == "ssh" && !target.starts_with("docker=");
    if !ssh && printed.is_none() && !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{}\n{}", out.trim(), err.trim()).trim().to_owned());
    }
    Ok(Ended {
        code: output.status.code().unwrap_or(-1),
        out: printed.map_or(&*out, |(_, printed)| printed).to_owned(),
        err: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
    })
}

fn failure(ctx: &Ctx, host: &str, error: &str) -> String {
    ctx.format(ERROR_REMOTE, &[("host", host), ("error", error)])
}

/// What a check of the host found.
struct Probe {
    /// The system of the host as the registry names it.
    os: &'static str,
    arch: &'static str,
    musl: bool,
    /// The path of the first program asked for that is on the `PATH`.
    program: Option<String>,
    /// The path and the version of the program of the [`Adapter`], when npm is there as well.
    cli: Option<(String, String)>,
}

/// Reads the system of the host with `uname` and looks for the programs `names` and the one of
/// `adapter`. Hosts that are not Linux or macOS give an error.
fn probe(
    ctx: &Ctx,
    host: &str,
    names: &[&str],
    adapter: Option<&Adapter>,
) -> Result<Probe, String> {
    let mut script = "uname -sm; ls /lib/ld-musl-* 2>/dev/null | head -n 1\n".to_owned();
    // WSL appends the PATH of Windows, whose programs cannot run as the agent of the distribution.
    script.push_str(
        "at() { p=$(command -v \"$1\") && case $p in /mnt/[a-z]/*) false ;; /*) ;; *) false ;; esac; }\n",
    );
    let found: String = (names.iter())
        .map(|name| format!("at {} && echo \"$p\" && break\n", sq(name)))
        .collect();
    script.push_str(&format!("echo '{MARK}'; while :; do\n{found}break; done\n"));
    if let Some(adapter) = adapter {
        script.push_str(&format!(
            "echo '{MARK}'; at npm && at {} && echo \"$p\" && \"$p\" --version </dev/null\n",
            sq(adapter.program)
        ));
    }
    script.push_str("exit 0");
    let ended = exec(host, &script).map_err(|error| failure(ctx, host, &error))?;
    if ended.code == SSH_FAILED {
        let refused = ended.err.contains("Permission denied (");
        if refused && !host.starts_with("docker=") {
            return Err(ctx.format(ERROR_REMOTE_LOGIN, &[("host", host), ("error", &ended.err)]));
        }
        return Err(failure(ctx, host, &ended.err));
    }
    let unsupported = || ctx.format(ERROR_REMOTE_UNSUPPORTED, &[("host", host)]);
    if ended.code != 0 {
        return Err(unsupported());
    }
    let marker = format!("{MARK}\n");
    let mut parts = ended.out.split(marker.as_str()).map(str::lines);
    let mut system = parts.next().ok_or_else(unsupported)?;
    let mut words = system.next().unwrap_or_default().split_whitespace();
    let os = match words.next() {
        Some("Linux") => "linux",
        Some("Darwin") => "darwin",
        _ => return Err(unsupported()),
    };
    let arch = match words.next() {
        Some("x86_64" | "amd64") => "x86_64",
        Some("aarch64" | "arm64") => "aarch64",
        _ => return Err(unsupported()),
    };
    Ok(Probe {
        os,
        arch,
        musl: system.next().is_some_and(|line| !line.trim().is_empty()),
        program: parts
            .next()
            .and_then(|mut found| found.next())
            .map(str::to_owned),
        cli: parts.next().and_then(|mut found| {
            let path = found.next()?.to_owned();
            Some((path, found.collect()))
        }),
    })
}

/// The end of the script that checks a path, after `root` and `p` are set. It resolves the links of
/// the part of the path that exists and fails when the path leaves the folder.
const INSIDE: &str = r#"root=$(cd -P -- "$root" && pwd -P) || exit 1
n=0
while [ -L "$p" ]; do
  n=$((n + 1))
  [ "$n" -le 40 ] || exit 1
  to=$(readlink "$p") || exit 1
  case $to in /*) p=$to ;; *) p=${p%/*}/$to ;; esac
done
rest=/${p##*/}
p=${p%/*}
while [ -n "$p" ] && [ ! -d "$p" ]; do
  [ ! -L "$p" ] || exit 1
  rest=/${p##*/}$rest
  p=${p%/*}
done
p=$(cd -P -- "${p:-/}" && pwd -P) || exit 1
p=${p%/}$rest/
case $p in */../*) exit 1 ;; esac
case $p in "${root%/}"/*) p=/${p#"${root%/}"/} ;; *) exit 1 ;; esac
"#;

/// Whether the absolute path `path` lies in the folder `root` of the host when links are resolved.
/// A path to `write` must also lie outside `.git`.
pub fn inside(host: &str, root: &str, path: &str, write: bool) -> Result<bool, String> {
    let git = "case $p in */.[gG][iI][tT]/*) exit 1 ;; esac";
    let script = format!(
        "root={}; p={}\n{INSIDE}{}",
        sq(root),
        sq(path),
        if write { git } else { "" }
    );
    let ended = exec(host, &script)?;
    match ended.code {
        SSH_FAILED => Err(ended.err),
        code => Ok(code == 0),
    }
}

/// Whether nothing exists at `path` on the host. It is `false` when the check fails.
pub fn absent(host: &str, path: &str) -> bool {
    let path = sq(path);
    exec(
        host,
        &format!("[ -e {path} ] || [ -L {path} ] || echo absent"),
    )
    .is_ok_and(|ended| ended.code == 0 && ended.out.trim() == "absent")
}

/// Removes the regular file `path` on the host after verifying in the same remote command that
/// it is not a symlink, resolves inside `root`, and lies outside `.git`.
pub fn delete_inside(ctx: &Ctx, host: &str, root: &str, path: &str) -> Result<(), String> {
    let script = format!(
        "root={}; p={}\n\
         case $p in /*) ;; *) exit 1 ;; esac\n\
         [ ! -L \"$p\" ] && [ -f \"$p\" ] || exit 1\n\
         {INSIDE}\
         case $p in */.[gG][iI][tT]/*) exit 1 ;; esac\n\
         rel=${{p#/}}; rel=${{rel%/}}\n\
         [ -n \"$rel\" ] || exit 1\n\
         target=\"${{root%/}}/$rel\"\n\
         [ ! -L \"$target\" ] && [ -f \"$target\" ] || exit 1\n\
         rm -f -- \"$target\"",
        sq(root),
        sq(path),
    );
    let ended = exec(host, &script).map_err(|error| failure(ctx, host, &error))?;
    if ended.code == 0 {
        Ok(())
    } else {
        let detail = if ended.err.is_empty() {
            "The file is outside the workspace folder or in .git."
        } else {
            &ended.err
        };
        Err(failure(ctx, host, detail))
    }
}

/// The shell text for a folder of an agent in the cache of the host.
fn cache_dir(label: &str) -> String {
    format!("\"$HOME/{CACHE}/\"{}", sq(label))
}

/// Downloads the program of `binary`, checks it against its checksum and unpacks it into the
/// cache of the host. Nothing is downloaded when the folder of this version exists or the program
/// is already `installed` on the host.
fn install_binary(
    ctx: &Ctx,
    host: &str,
    (id, version, name): (&str, &str, &str),
    binary: &Value,
    installed: Option<&str>,
    report: &dyn Fn(String),
) -> Result<Launch, String> {
    let (Some(url), Some(cmd)) = (binary["archive"].as_str(), binary["cmd"].as_str()) else {
        return Err(ctx.format(ERROR_NO_DOWNLOAD, &[("name", name)]));
    };
    let expected = binary["sha256"]
        .as_str()
        .filter(|hash| hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or_default();
    let label = agents::folder_label(id, version);
    let cmd = cmd.trim_start_matches("./");
    let lower = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    let unpack = if lower.ends_with(".zip") {
        "if command -v unzip >/dev/null 2>&1; then unzip -q -o \"$file\" -d \"$part\"; else tar -xf \"$file\" -C \"$part\"; fi".to_owned()
    } else if [".tar.gz", ".tgz", ".tar.bz2", ".tbz2"]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
    {
        "tar -xf \"$file\" -C \"$part\"".to_owned()
    } else {
        format!("cp \"$file\" \"$part\"/{}", sq(cmd))
    };
    let dir = cache_dir(&label);
    let script = format!(
        "set -e\n\
         dir={dir}\n\
         prog=\"$dir\"/{cmd}\n\
         if [ -f \"$prog\" ]; then printf '%s\\n' \"$prog\"; exit 0; fi\n\
         found={found}; sum={sum}\n\
         if [ -n \"$found\" ]; then printf '%s\\n' \"$found\"; exit 0; fi\n\
         [ -n \"$sum\" ] || exit {NO_SUM}\n\
         command -v curl >/dev/null 2>&1 || exit {NO_CURL}\n\
         mkdir -p \"$HOME/{CACHE}\"\n\
         part=\"$dir.$$.partial\"; file=\"$dir.$$.download\"\n\
         rm -rf \"$part\" \"$file\"; mkdir -p \"$part\"\n\
         trap 'rm -rf \"$part\" \"$file\"' EXIT\n\
         curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
           --max-time 1800 --max-filesize 2000000000 --output \"$file\" {url}\n\
         if command -v sha256sum >/dev/null 2>&1; then got=$(sha256sum \"$file\" | cut -d' ' -f1)\n\
         elif command -v shasum >/dev/null 2>&1; then got=$(shasum -a 256 \"$file\" | cut -d' ' -f1)\n\
         else exit {NO_HASH}; fi\n\
         [ \"$got\" = \"$sum\" ] || exit {BAD_SUM}\n\
         {unpack}\n\
         chmod +x \"$part\"/{cmd}\n\
         if [ ! -d \"$dir\" ]; then mv \"$part\" \"$dir\" 2>/dev/null || [ -f \"$prog\" ] || {{ rm -rf \"$dir\"; mv \"$part\" \"$dir\"; }}; elif [ ! -f \"$prog\" ]; then rm -rf \"$dir\"; mv \"$part\" \"$dir\"; fi\n\
         printf '%s\\n' \"$prog\"\n",
        cmd = sq(cmd),
        url = sq(url),
        found = sq(installed.unwrap_or_default()),
        sum = sq(&expected.to_ascii_lowercase()),
    );
    if installed.is_none() {
        report(ctx.format(STEP_DOWNLOAD, &[("name", name)]));
    }
    let ended = exec(host, &script).map_err(|error| failure(ctx, host, &error))?;
    match ended.code {
        0 => {}
        SSH_FAILED => return Err(failure(ctx, host, &ended.err)),
        NO_HASH => return Err(ctx.tr(ERROR_NO_HASH)),
        BAD_SUM => return Err(ctx.format(ERROR_CHECKSUM, &[("name", name)])),
        NO_SUM => return Err(ctx.format(ERROR_NO_CHECKSUM, &[("name", name)])),
        NO_CURL => return Err(ctx.format(ERROR_REMOTE_NO_CURL, &[("host", host)])),
        _ => {
            let error = agents::tail(&ended.err, 600).trim().to_owned();
            return Err(ctx.format(ERROR_DOWNLOAD, &[("name", name), ("error", &error)]));
        }
    }
    let program = ended.out.lines().last().unwrap_or_default().trim();
    if program.is_empty() {
        return Err(ctx.format(ERROR_NO_BIN, &[("name", name)]));
    }
    Ok(Launch {
        program: program.to_owned(),
        args: agents::strings(&binary["args"]),
        env: agents::environment(&binary["env"]),
        input: String::new(),
    })
}

/// An npm package for the host.
struct Package<'a> {
    names: (&'a str, &'a str, &'a str),
    /// The package with its version.
    spec: String,
    /// The entry of the registry.
    entry: &'a Value,
    adapter: Option<&'a Adapter>,
    /// The path and the version of the program of the adapter on the host.
    cli: Option<&'a (String, String)>,
}

impl Package<'_> {
    /// The launch of the program that an npm install in the folder `dir` (shell text) provides.
    /// `None` when it is not there or lacks the program that it runs.
    fn launch(&self, host: &str, dir: &str) -> Result<Option<Launch>, String> {
        let package = agents::package_name(&self.spec);
        let bundle = self.adapter.map_or("", |adapter| adapter.bundle);
        let script = format!(
            "dir={dir}\n\
             cat \"$dir/node_modules\"/{manifest} 2>/dev/null\n\
             echo '{MARK}'\n\
             ls -1 \"$dir/node_modules/.bin\" 2>/dev/null\n\
             echo '{MARK}'\n\
             printf '%s\\n' \"$dir\"\n\
             ls -d \"$dir/node_modules\"/{bundle}* 2>/dev/null\n",
            manifest = sq(&format!("{package}/package.json")),
            bundle = sq(bundle),
        );
        let ended = exec(host, &script)?;
        let marker = format!("{MARK}\n");
        let mut parts = ended.out.split(marker.as_str());
        let (manifest, listing, mut folder) = (
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default().lines(),
        );
        let root = folder.next().unwrap_or_default();
        let Ok(manifest) = serde_json::from_str::<Value>(manifest) else {
            return Ok(None);
        };
        let mut env = agents::environment(&self.entry["env"]);
        if let Some(adapter) = self.adapter {
            let fits = |cli: &&(String, String)| adapter.accepts(&manifest, &cli.1);
            match self.cli.filter(fits) {
                Some((path, _)) => env.push((adapter.variable.to_owned(), path.clone())),
                None if folder.next().is_none() => return Ok(None),
                None => {}
            }
        }
        Ok(agents::pick_bin(&manifest["bin"], package)
            .filter(|bin| listing.lines().any(|line| line == bin))
            .map(|bin| Launch {
                program: format!("{root}/node_modules/.bin/{bin}"),
                args: agents::strings(&self.entry["args"]),
                env,
                input: String::new(),
            }))
    }

    /// Installs the package into the cache of the host. Nothing is installed when the folder of
    /// this version exists or the program is already `installed` on the host. A `light` install
    /// leaves out the program of the package.
    fn install(
        &self,
        ctx: &Ctx,
        host: &str,
        installed: Option<&str>,
        light: bool,
        report: &dyn Fn(String),
    ) -> Result<Launch, String> {
        let (id, version, name) = self.names;
        let label = agents::folder_label(id, version);
        let fail = |error: &str| ctx.format(ERROR_DOWNLOAD, &[("name", name), ("error", error)]);
        let launch = |dir: &str| self.launch(host, dir).map_err(|e| failure(ctx, host, &e));
        let dir = cache_dir(&label);
        if let Some(launch) = launch(&dir)? {
            return Ok(launch);
        }
        if let Some(program) = installed {
            return Ok(Launch {
                program: program.to_owned(),
                args: agents::strings(&self.entry["args"]),
                env: agents::environment(&self.entry["env"]),
                input: String::new(),
            });
        }
        report(ctx.format(STEP_NPM, &[("name", name)]));
        let partial = cache_dir(&format!("{label}.{}.partial", crate::store::temp_suffix()));
        let script = format!(
            "set -e\n\
             command -v npm >/dev/null 2>&1 || exit {NO_NPM}\n\
             mkdir -p \"$HOME/{CACHE}\"\n\
             part={partial}\n\
             rm -rf \"$part\"; mkdir -p \"$part\"\n\
             npm install --prefix \"$part\" --no-audit --no-fund --no-save {omit} {spec} >&2\n",
            omit = if light { "--omit=optional" } else { "" },
            spec = sq(&self.spec),
        );
        let ended = exec(host, &script).map_err(|error| failure(ctx, host, &error))?;
        match ended.code {
            0 => {}
            SSH_FAILED => return Err(failure(ctx, host, &ended.err)),
            NO_NPM => return Err(ctx.format(ERROR_REMOTE_NO_NPM, &[("host", host)])),
            _ => {
                let _ = exec(host, &format!("rm -rf -- {partial}"));
                return Err(fail(agents::tail(&ended.err, 600).trim()));
            }
        }
        let no_bin = || ctx.format(ERROR_NO_BIN, &[("name", name)]);
        if launch(&partial)?.is_none() {
            let _ = exec(host, &format!("rm -rf -- {partial}"));
            return Err(no_bin());
        }
        if let Some(done) = launch(&dir)? {
            let _ = exec(host, &format!("rm -rf -- {partial}"));
            return Ok(done);
        }
        let finish = format!(
            "set -e\ndir={dir}\npart={partial}\ntrap 'rm -rf -- \"$part\"' EXIT\nrm -rf -- \"$dir\"\nmv \"$part\" \"$dir\"\n"
        );
        let ended = exec(host, &finish).map_err(|error| failure(ctx, host, &error))?;
        if ended.code != 0 {
            return Err(fail(&ended.err));
        }
        launch(&dir)?.ok_or_else(no_bin)
    }
}

/// Makes the launch description of `agent` for the host: the program in the cache or on the `PATH`
/// of the host, installed first when it is not there yet. `report` receives the step in progress.
pub fn prepare(
    ctx: &Ctx,
    host: &str,
    agent: &AgentInfo,
    settings: &Settings,
    report: &dyn Fn(String),
) -> Result<Launch, String> {
    report(ctx.format(STEP_REMOTE, &[("host", host)]));
    if valid_host(&split_target(host).0) {
        read_path(host);
    }
    let mut launch = if agents::is_custom(&agent.id) {
        probe(ctx, host, &[], None)?;
        agents::custom(ctx, &agent.id)?
    } else {
        let registry = agents::registry(ctx, report)?;
        let entry = registry["agents"]
            .as_array()
            .and_then(|agents| agents.iter().find(|known| known["id"] == agent.id))
            .ok_or_else(|| ctx.format(ERROR_NO_AGENT, &[("name", &agent.name)]))?;
        let version = entry["version"].as_str().unwrap_or_default();
        let distribution = &entry["distribution"];
        let names = (agent.id.as_str(), version, agent.name.as_str());
        let adapter = agents::adapter(&agent.id);
        let package = distribution["npx"]["package"].as_str();
        let mut programs: Vec<&str> = distribution["binary"]
            .as_object()
            .and_then(|systems| systems.values().find_map(|system| system["cmd"].as_str()))
            .map(|cmd| agents::program_name(&agent.id, cmd))
            .into_iter()
            .collect();
        programs.extend(
            package
                .map(|package| agents::package_programs(agents::package_name(package)))
                .unwrap_or_default(),
        );
        let found = probe(ctx, host, &programs, adapter)?;
        let installed = found.program.as_deref();
        let package = package.map(|package| Package {
            names,
            spec: agents::pinned(package, version),
            entry: &distribution["npx"],
            adapter,
            cli: found.cli.as_ref(),
        });
        // The package alone is enough for a program that is on the host.
        let light = package
            .as_ref()
            .filter(|package| package.cli.is_some())
            .and_then(|package| package.install(ctx, host, installed, true, report).ok());
        if let Some(launch) = light {
            launch
        } else if let Some(binary) =
            agents::binary_for(&distribution["binary"], found.os, found.arch, found.musl)
        {
            install_binary(ctx, host, names, binary, installed, report)?
        } else if let Some(package) = package {
            package.install(ctx, host, installed, false, report)?
        } else {
            return Err(ctx.format(ERROR_NO_DOWNLOAD, &[("name", &agent.name)]));
        }
    };
    launch
        .env
        .extend(agents::key_env(ctx, agent.family, settings)?);
    Ok(launch)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Evaluates a single quoted shell word under either POSIX `sh` or `fish` quoting rules.
    fn eval_word(word: &str, fish: bool) -> String {
        let mut out = String::new();
        let mut chars = word.chars();
        enum Mode {
            Plain,
            Single,
            Double,
        }
        let mut mode = Mode::Plain;
        while let Some(c) = chars.next() {
            match mode {
                Mode::Plain => match c {
                    '\'' => mode = Mode::Single,
                    '"' => mode = Mode::Double,
                    '\\' => out.push(chars.next().expect("dangling escape")),
                    _ => panic!("unexpected unquoted char {c:?} in {word}"),
                },
                Mode::Single => match c {
                    '\'' => mode = Mode::Plain,
                    '\\' if fish => {
                        panic!("backslash inside single quotes is unsafe in fish: {word}");
                    }
                    other => out.push(other),
                },
                Mode::Double => match c {
                    '"' => mode = Mode::Plain,
                    '\\' => {
                        let next = chars.next().expect("dangling double-quote escape");
                        assert!(matches!(next, '\\' | '"' | '$' | '`'));
                        out.push(next);
                    }
                    '$' | '`' => panic!("unexpected expansion in double quotes: {word}"),
                    other => out.push(other),
                },
            }
        }
        assert!(matches!(mode, Mode::Plain), "unterminated quote in {word}");
        out
    }

    #[test]
    fn wsl_agent_and_terminals_use_the_workspace_distribution_and_keep_keys_off_argv() {
        let target = "wsl=Ubuntu-24.04";
        let dir = "/home/user/my project";
        let agent = Launch {
            program: "agent".into(),
            args: vec!["--acp".into()],
            env: vec![("API_KEY".into(), "private-value".into())],
            input: String::new(),
        };
        let launch = wrap(target, dir, &agent);
        assert_eq!(launch.program, "wsl.exe");
        assert_eq!(&launch.args[..4], ["~", "-d", "Ubuntu-24.04", "--exec"]);
        assert_eq!(launch.input, "private-value\n");
        assert!(!launch.args.iter().any(|arg| arg.contains("private-value")));
        for argv in [
            terminal_argv(target, dir, "pwd", &[]),
            words_argv(target, dir, &["login".into()], &[]),
        ] {
            assert_eq!(&argv[..5], ["wsl.exe", "~", "-d", "Ubuntu-24.04", "--exec"]);
        }
    }

    #[test]
    fn sq_is_safe_for_both_posix_sh_and_fish() {
        let samples = [
            "",
            "plain",
            r#"a\'";id;#"#,
            r"a\",
            r"a\b",
            r"a\'b",
            "it's $HOME `id` $(id)",
            "line1\nline2",
        ];
        for sample in samples {
            let once = sq(sample);
            assert_eq!(eval_word(&once, false), sample);
            assert_eq!(eval_word(&once, true), sample);

            let twice = sq(&once);
            assert_eq!(eval_word(&eval_word(&twice, true), false), sample);
            assert_eq!(eval_word(&eval_word(&twice, false), true), sample);
        }
        assert_eq!(sq(r"a\"), r#"'a'"\\"''"#);
        assert_eq!(sq(r#"a\'";id;#"#), r#"'a'"\\"''"'"'";id;#'"#);
    }
}
