//! The agents the panel offers, the registry they come from, and how each one is installed
//! and started.

use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::acp::Launch;
use crate::chats;
use crate::page;
use crate::remote;
use crate::state::{Ctx, Dirty, Settings, Workspace};
use crate::store::{Custom, Memory, data_dir, icon_dir, temp_suffix};
use crate::text::*;

const REGISTRY_URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const REGISTRY_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
const REGISTRY_MAX_BYTES: &str = "16000000";
const DOWNLOAD_SECONDS: &str = "1800";
/// The longest wait for a program that prints its version.
const VERSION_WAIT: Duration = Duration::from_secs(10);

/// Held while an agent is installed, so that a second start waits for the first.
static INSTALLING: Mutex<()> = Mutex::new(());

/// The company whose API key an agent can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Anthropic,
    OpenAi,
    Gemini,
}

/// The id of the first agent with a command of the user. The ids of the others start with it and
/// a colon.
pub const CUSTOM: &str = "custom";
/// The id of the entry that adds a custom agent.
pub const CUSTOM_NEW: &str = "custom:new";
/// The agent chosen when nothing was chosen before.
pub const DEFAULT_AGENT: &str = "claude-acp";
/// The icon of an agent that has no downloaded one.
pub const FALLBACK_ICON: &str = "winc:cpu";
const MAX_ICON_BYTES: u64 = 64 * 1024;
const MAX_KEY_BYTES: u64 = 64 * 1024;

/// Registry ids in picker order, ahead of the alphabetical entries.
const POPULAR: &[&str] = &[
    "claude-acp",
    "codex-acp",
    "gemini",
    "github-copilot-cli",
    "cursor",
    "opencode",
    "cline",
    "qwen-code",
    "kimi-code",
    "amp-acp",
    "goose",
    "auggie",
    "junie",
    "kiro",
    "factory-droid",
    "devin",
    "kilo",
    "mistral-vibe",
    "grok-build",
    "antigravity-acp",
    "gitlab-duo",
    "codebuddy-code",
    "qoder",
];

/// An agent whose npm package runs the command line program of another package, which it brings
/// along as an optional dependency.
pub struct Adapter {
    id: &'static str,
    /// The command line program.
    pub program: &'static str,
    /// The variable that names the program to run in place of the one of the package.
    pub variable: &'static str,
    /// The field of the package manifest with the oldest version of the program that works.
    minimum: &'static str,
    /// The start of the path of the optional dependency in `node_modules`.
    pub bundle: &'static str,
}

const ADAPTERS: [Adapter; 2] = [
    Adapter {
        id: "claude-acp",
        program: "claude",
        variable: "CLAUDE_CODE_EXECUTABLE",
        minimum: "minimumClaudeCodeVersion",
        bundle: "@anthropic-ai/claude-agent-sdk-",
    },
    Adapter {
        id: "codex-acp",
        program: "codex",
        variable: "CODEX_PATH",
        minimum: "minimumCodexVersion",
        bundle: "@openai/codex-",
    },
];

pub fn adapter(id: &str) -> Option<&'static Adapter> {
    ADAPTERS.iter().find(|adapter| adapter.id == id)
}

impl Adapter {
    /// Whether a program that prints `version` is new enough for the package with `manifest`.
    pub fn accepts(&self, manifest: &Value, version: &str) -> bool {
        manifest[self.minimum]
            .as_str()
            .and_then(version_in)
            .is_some_and(|least| version_in(version).is_some_and(|version| version >= least))
    }

    /// Whether the npm install in `folder` holds the program of the package.
    fn bundled(&self, folder: &Path) -> bool {
        let Some((scope, start)) = self.bundle.split_once('/') else {
            return false;
        };
        fs::read_dir(folder.join("node_modules").join(scope))
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().starts_with(start))
    }

    /// The program on the `PATH` when it is new enough for the npm install in `folder`.
    fn installed(&self, folder: &Path, package: &str) -> Option<PathBuf> {
        let program = program_on_path(self.program)?;
        let manifest = manifest(&folder.join("node_modules"), package)?;
        let mut command = Command::new(&program);
        command.arg("--version");
        let version = remote::output_within(&mut command, VERSION_WAIT)?;
        self.accepts(&manifest, &version).then_some(program)
    }
}

/// The first version such as `1.2.3` in `text`.
fn version_in(text: &str) -> Option<[u64; 3]> {
    text.split(|c: char| !c.is_ascii_digit() && c != '.')
        .find_map(|word| {
            let mut parts = word.split('.').map(|part| part.parse().ok());
            Some([parts.next()??, parts.next()??, parts.next()??])
        })
}

/// Where the program of an agent comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Not known: the custom command, or an agent the registry does not describe.
    Unknown,
    /// A download. The program is `cmd` in the folder `folder` of the agents folder, or the one
    /// of the npm package `package` in that folder.
    Download {
        folder: String,
        cmd: String,
        package: Option<String>,
    },
    /// An npm package installed into the folder `folder` of the agents folder.
    Npm { folder: String, package: String },
}

/// Whether an agent can start without further setup on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    /// The program is in the cache.
    Cached,
    /// The program is not in the cache, but it is on the PATH.
    OnPath,
    /// The program is downloaded or installed the first time the agent starts.
    Downloads,
    /// The program is an npm package that is not installed and npm is not on the PATH.
    NeedsNode,
}

/// An agent in the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentInfo {
    /// The id in the registry, or [`CUSTOM`].
    pub id: String,
    pub name: String,
    /// The description in the registry, empty when that is not known.
    pub description: String,
    /// A path relative to the plugin folder, or a built-in icon.
    pub icon: String,
    pub family: Option<Family>,
    pub source: Source,
}

impl AgentInfo {
    /// Whether the agent can start on this machine without setup. `None` when that is not known.
    pub fn readiness(&self) -> Option<Readiness> {
        let agents = data_dir().join("agents");
        match &self.source {
            Source::Unknown => None,
            Source::Download {
                folder,
                cmd,
                package,
            } => {
                let folder = agents.join(folder);
                let program = folder.join(cmd.trim_start_matches("./"));
                let npm = |package: &String| self.npm_ready(&folder, package);
                Some(if program.is_file() || package.as_ref().is_some_and(npm) {
                    Readiness::Cached
                } else if program_on_path(program_name(&self.id, cmd)).is_some() {
                    Readiness::OnPath
                } else {
                    Readiness::Downloads
                })
            }
            Source::Npm { folder, package } => {
                Some(if self.npm_ready(&agents.join(folder), package) {
                    Readiness::Cached
                } else if installed_npm_program(package).is_some() {
                    Readiness::OnPath
                } else if on_path(&[command_file("npm")]).is_some() {
                    Readiness::Downloads
                } else {
                    Readiness::NeedsNode
                })
            }
        }
    }

    /// Whether the npm install in `folder` holds the program of `package` and what it runs.
    fn npm_ready(&self, folder: &Path, package: &str) -> bool {
        npm_program(folder, package).is_some()
            && adapter(&self.id).is_none_or(|adapter| {
                adapter.bundled(folder) || program_on_path(adapter.program).is_some()
            })
    }

    /// The program on the `PATH` that the agent connects to the panel, such as `pi` for `pi-acp`.
    pub fn adapted(&self) -> Option<&str> {
        self.id
            .strip_suffix("-acp")
            .filter(|name| program_on_path(name).is_some())
    }
}

/// The folders of the `PATH`. Relative folders are skipped.
fn path_folders() -> Vec<PathBuf> {
    std::env::var_os("PATH")
        .map(|path| {
            std::env::split_paths(&path)
                .filter(|dir| dir.is_absolute())
                .collect()
        })
        .unwrap_or_default()
}

/// The first file with one of the `names` in the folders of the `PATH`.
fn on_path(names: &[String]) -> Option<PathBuf> {
    path_folders()
        .into_iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| path.is_file())
}

/// The program `name`, given without a Windows extension, on the `PATH`.
fn program_on_path(name: &str) -> Option<PathBuf> {
    on_path(&if cfg!(windows) {
        vec![command_name(name), command_file(name)]
    } else {
        vec![name.to_owned()]
    })
}

/// The path of the program `name` when it is on the `PATH`, else `name`.
pub fn found(name: &str) -> String {
    program_on_path(name).map_or_else(
        || name.to_owned(),
        |path| path.to_string_lossy().into_owned(),
    )
}

/// The name under which the program `cmd` of the registry agent `id` is installed, without its
/// folder, system and Windows extension.
pub fn program_name<'a>(id: &str, cmd: &'a str) -> &'a str {
    // The installer of Antigravity CLI names it `agy`. `antigravity` can be the desktop editor.
    if id == "antigravity-acp" {
        return "agy";
    }
    let name = cmd.rsplit(['/', '\\']).next().unwrap_or(cmd);
    let name = name
        .strip_suffix(".exe")
        .or_else(|| name.strip_suffix(".cmd"))
        .unwrap_or(name);
    ["-darwin-", "-linux-", "-windows-"]
        .iter()
        .find_map(|system| name.split_once(system))
        .map_or(name, |(name, _)| name)
}

/// The names that the program of an npm package can have, such as `gemini` for
/// `@google/gemini-cli`.
pub fn package_programs(package: &str) -> Vec<&str> {
    let last = package.rsplit('/').next().unwrap_or(package);
    let short = last
        .strip_suffix("-cli")
        .or_else(|| last.strip_suffix("-code"));
    std::iter::once(last)
        .filter(|name| *name != "cli")
        .chain(short)
        .collect()
}

/// Whether the agent is started by a command of the user.
pub fn is_custom(id: &str) -> bool {
    id.strip_prefix(CUSTOM)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
}

fn family_of(id: &str) -> Option<Family> {
    match id {
        "claude-acp" => Some(Family::Anthropic),
        "codex-acp" => Some(Family::OpenAi),
        "gemini" => Some(Family::Gemini),
        _ => None,
    }
}

/// Replaces the custom agents of `list` by those of `memory` and ends it with the entry that adds
/// one.
pub fn with_customs(ctx: &Ctx, mut list: Vec<AgentInfo>, memory: &Memory) -> Vec<AgentInfo> {
    let entry = |id: &str, name: String| AgentInfo {
        id: id.to_owned(),
        name,
        description: String::new(),
        icon: "winc:code".to_owned(),
        family: None,
        source: Source::Unknown,
    };
    list.retain(|agent| !is_custom(&agent.id));
    let customs = memory.customs.iter();
    list.extend(customs.map(|custom| entry(&custom.id, custom.label())));
    list.push(entry(CUSTOM_NEW, ctx.tr(UI_CUSTOM_SETUP_ENTRY)));
    list
}

/// Hands the custom agents that the chat has stored to all chats.
pub fn publish_customs(ctx: &Ctx) {
    let customs = ctx.lock().memory.customs.clone();
    for chat in chats::all(ctx) {
        {
            let mut state = chat.lock();
            state.memory.customs.clone_from(&customs);
            let list = std::mem::take(&mut state.agents);
            state.agents = with_customs(ctx, list, &state.memory);
        }
        page::touch(&chat, &[Dirty::Status, Dirty::Picker]);
    }
}

/// The agents offered when no registry has been loaded yet.
fn fallback() -> Vec<AgentInfo> {
    let entry = |id: &str, name: &str| AgentInfo {
        id: id.to_owned(),
        name: name.to_owned(),
        description: String::new(),
        icon: cached_icon(id),
        family: family_of(id),
        source: Source::Unknown,
    };
    vec![
        entry("claude-acp", "Claude"),
        entry("codex-acp", "Codex"),
        entry("gemini", "Gemini CLI"),
    ]
}

fn icon_file(id: &str) -> Option<PathBuf> {
    let safe = !id.is_empty()
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    safe.then(|| icon_dir().join(format!("{id}.svg")))
}

/// The registry entries that can be started on this system: a download for it or an npx
/// package, and not marked as a legacy entry.
fn listed(registry: &Value) -> Vec<&Value> {
    registry["agents"]
        .as_array()
        .map(|agents| {
            agents
                .iter()
                .filter(|agent| {
                    let distribution = &agent["distribution"];
                    let startable = binary_for_system(&distribution["binary"]).is_some()
                        || distribution["npx"].is_object();
                    let legacy = agent["name"]
                        .as_str()
                        .is_some_and(|name| name.to_ascii_lowercase().contains("legacy"));
                    agent["id"].as_str().is_some_and(|id| !is_custom(id))
                        && agent["name"].is_string()
                        && startable
                        && !legacy
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Where the registry entry `agent` gets its program from. A download comes before an npm
/// package, as when the agent starts.
fn source_of(id: &str, agent: &Value) -> Source {
    let version = agent["version"].as_str().unwrap_or_default();
    let distribution = &agent["distribution"];
    let package = distribution["npx"]["package"]
        .as_str()
        .map(|package| package_name(package).to_owned());
    if let Some(cmd) =
        binary_for_system(&distribution["binary"]).and_then(|binary| binary["cmd"].as_str())
    {
        return Source::Download {
            folder: folder_label(id, version),
            cmd: cmd.to_owned(),
            package,
        };
    }
    match package {
        Some(package) => Source::Npm {
            folder: folder_label(id, version),
            package,
        },
        None => Source::Unknown,
    }
}

fn cached_icon(id: &str) -> String {
    if icon_file(id).is_some_and(|path| path.is_file()) {
        format!(".winc-agents/icons/{id}.svg")
    } else {
        FALLBACK_ICON.to_owned()
    }
}

fn list_from(registry: &Value) -> Vec<AgentInfo> {
    let mut agents: Vec<AgentInfo> = listed(registry)
        .into_iter()
        .map(|agent| {
            let id = agent["id"].as_str().unwrap_or_default();
            let name = agent["name"].as_str().unwrap_or(id);
            AgentInfo {
                id: id.to_owned(),
                // Every entry of the list is an agent, so the word is left out of the names.
                name: name.strip_suffix(" Agent").unwrap_or(name).to_owned(),
                description: agent["description"].as_str().unwrap_or_default().to_owned(),
                icon: cached_icon(id),
                family: family_of(id),
                source: source_of(id, agent),
            }
        })
        .collect();
    agents.sort_by_cached_key(|agent| {
        let rank = POPULAR
            .iter()
            .position(|&id| id == agent.id)
            .unwrap_or(POPULAR.len());
        (rank, agent.name.to_lowercase())
    });
    agents
}

fn cached_registry() -> Option<Value> {
    let bytes = fs::read(data_dir().join("registry.json")).ok()?;
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(|value| value["agents"].is_array())
}

/// The agents of the cached registry, or the built-in few when there is none.
pub fn load_list() -> Vec<AgentInfo> {
    match cached_registry() {
        Some(registry) => list_from(&registry),
        None => fallback(),
    }
}

/// The agent `id` in `agents`. An id that is not listed gets a plain entry.
pub fn find(agents: &[AgentInfo], id: &str) -> AgentInfo {
    agents
        .iter()
        .find(|agent| agent.id == id)
        .cloned()
        .unwrap_or_else(|| AgentInfo {
            id: id.to_owned(),
            name: id.to_owned(),
            description: String::new(),
            icon: cached_icon(id),
            family: family_of(id),
            source: Source::Unknown,
        })
}

/// Why preparing an agent launch did not produce a command to start.
pub enum PrepareError {
    /// The agent is not cached locally yet and requires explicit user confirmation before downloading.
    NeedsInstall,
    /// The user cancelled while downloading or installing.
    Cancelled,
    /// Preparation failed with a user-facing message.
    Failed(String),
}

/// Whether `agent` is not installed locally yet and should ask before downloading.
pub fn needs_install(agent: &AgentInfo, workspace: &Workspace) -> bool {
    workspace.host.is_none()
        && matches!(
            agent.readiness(),
            Some(Readiness::Downloads | Readiness::NeedsNode)
        )
}

/// Makes the launch description of `agent`. A download that is not cached yet is taken from the
/// `PATH`, or installed first when `allow_install` is true. `report` receives the step in
/// progress; `cancelled` stops in-flight downloads and cleans up partial files.
pub fn prepare(
    ctx: &Ctx,
    agent: &AgentInfo,
    settings: &Settings,
    allow_install: bool,
    report: &dyn Fn(String),
    cancelled: &dyn Fn() -> bool,
) -> Result<Launch, PrepareError> {
    let host = ctx
        .lock()
        .workspace
        .as_ref()
        .and_then(|workspace| workspace.host.clone());
    if let Some(host) = host {
        return remote::prepare(ctx, &host, agent, settings, report).map_err(PrepareError::Failed);
    }
    let mut launch = if is_custom(&agent.id) {
        let mut launch = custom(ctx, &agent.id).map_err(PrepareError::Failed)?;
        // Windows adds only .exe to a bare name, and npm installs .cmd files.
        if cfg!(windows)
            && Path::new(&launch.program).file_name() == Some(OsStr::new(&launch.program))
            && let Some(program) = program_on_path(&launch.program)
        {
            launch.program = program.to_string_lossy().into_owned();
        }
        launch
    } else {
        from_registry(
            ctx,
            &agent.id,
            &agent.name,
            allow_install,
            report,
            cancelled,
        )?
    };
    launch
        .env
        .extend(key_env(ctx, agent.family, settings).map_err(PrepareError::Failed)?);
    Ok(launch)
}

/// The stored command of the custom agent `id`.
pub fn custom(ctx: &Ctx, id: &str) -> Result<Launch, String> {
    let state = ctx.lock();
    let known = state.memory.custom(id);
    known.map(custom_launch).ok_or_else(|| ctx.tr(ERROR_CUSTOM))
}

pub fn custom_launch(custom: &Custom) -> Launch {
    Launch {
        program: custom.command.trim().to_owned(),
        args: custom
            .args
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
        env: custom_env(&custom.env),
        input: String::new(),
    }
}

/// The environment variables of a custom agent, one `NAME=VALUE` per line. Blank lines, lines
/// without `=`, and invalid names are left out. A later line overrides an earlier one.
pub fn custom_env(text: &str) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let (name, value) = (name.trim(), value.trim());
        if !valid_env_name(name) {
            continue;
        }
        match vars.iter_mut().find(|(known, _)| known == name) {
            Some(known) => known.1 = value.to_owned(),
            None => vars.push((name.to_owned(), value.to_owned())),
        }
    }
    vars
}

fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The variable that hands the key in the key file of the user to an agent. Claude Code gets
/// an empty `ANTHROPIC_API_KEY` without one, so a key left in the environment is not used.
pub fn key_env(
    ctx: &Ctx,
    family: Option<Family>,
    settings: &Settings,
) -> Result<Vec<(String, String)>, String> {
    let (name, file) = match family {
        Some(Family::Anthropic) => ("ANTHROPIC_API_KEY", &settings.anthropic_key_file),
        Some(Family::OpenAi) => ("CODEX_API_KEY", &settings.openai_key_file),
        Some(Family::Gemini) => ("GEMINI_API_KEY", &settings.gemini_key_file),
        None => return Ok(Vec::new()),
    };
    if file.is_empty() {
        let blank = family == Some(Family::Anthropic);
        return Ok(if blank {
            vec![(name.to_owned(), String::new())]
        } else {
            Vec::new()
        });
    }
    let unreadable =
        |error: &str| ctx.format(ERROR_KEY_UNREADABLE, &[("path", file), ("error", error)]);
    let meta = fs::metadata(file).map_err(|error| unreadable(&error.to_string()))?;
    if !meta.is_file() {
        return Err(unreadable("not a regular file"));
    }
    if meta.len() > MAX_KEY_BYTES {
        return Err(unreadable("file is too large"));
    }
    let handle = fs::File::open(file).map_err(|error| unreadable(&error.to_string()))?;
    let meta = handle
        .metadata()
        .map_err(|error| unreadable(&error.to_string()))?;
    if !meta.is_file() {
        return Err(unreadable("not a regular file"));
    }
    if meta.len() > MAX_KEY_BYTES {
        return Err(unreadable("file is too large"));
    }
    let mut bytes = Vec::new();
    handle
        .take(MAX_KEY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| unreadable(&error.to_string()))?;
    if bytes.len() as u64 > MAX_KEY_BYTES {
        return Err(unreadable("file is too large"));
    }
    let text = String::from_utf8(bytes).map_err(|error| unreadable(&error.to_string()))?;
    let key = text.trim();
    if key.is_empty() || key.contains(char::is_whitespace) {
        return Err(ctx.format(ERROR_KEY_EMPTY, &[("path", file)]));
    }
    Ok(vec![(name.to_owned(), key.to_owned())])
}

fn from_registry(
    ctx: &Ctx,
    id: &str,
    name: &str,
    allow_install: bool,
    report: &dyn Fn(String),
    cancelled: &dyn Fn() -> bool,
) -> Result<Launch, PrepareError> {
    let registry = registry(ctx, report).map_err(PrepareError::Failed)?;
    let entry = registry["agents"]
        .as_array()
        .and_then(|agents| agents.iter().find(|agent| agent["id"] == id))
        .ok_or_else(|| PrepareError::Failed(ctx.format(ERROR_NO_AGENT, &[("name", name)])))?;
    let version = entry["version"].as_str().unwrap_or_default();
    let distribution = &entry["distribution"];
    let npm = |light| {
        let package = distribution["npx"]["package"].as_str()?;
        Some(install_npm(
            ctx,
            (id, version, name),
            &pinned(package, version),
            &distribution["npx"],
            (allow_install, light),
            report,
            cancelled,
        ))
    };
    // The package alone is enough for a program that is on the `PATH`.
    let light = adapter(id).is_some_and(|adapter| program_on_path(adapter.program).is_some())
        && on_path(&[command_file("npm")]).is_some();
    if light && let Some(done @ (Ok(_) | Err(PrepareError::Cancelled))) = npm(true) {
        return done;
    }
    if let Some(binary) = binary_for_system(&distribution["binary"]) {
        return install(
            ctx,
            (id, version, name),
            binary,
            allow_install,
            report,
            cancelled,
        );
    }
    npm(false).unwrap_or_else(|| {
        Err(PrepareError::Failed(
            ctx.format(ERROR_NO_DOWNLOAD, &[("name", name)]),
        ))
    })
}

/// The package with its version. A package without a version gets the version of the agent.
pub fn pinned(package: &str, version: &str) -> String {
    if package.get(1..).is_some_and(|rest| rest.contains('@')) || version.is_empty() {
        package.to_owned()
    } else {
        format!("{package}@{version}")
    }
}

pub fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

pub fn environment(value: &Value) -> Vec<(String, String)> {
    value.as_object().map_or_else(Vec::new, |map| {
        map.iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect()
    })
}

fn is_musl() -> bool {
    cfg!(target_os = "linux")
        && fs::read_dir("/lib").is_ok_and(|mut dir| {
            dir.any(|entry| {
                entry.is_ok_and(|entry| entry.file_name().to_string_lossy().starts_with("ld-musl-"))
            })
        })
}

/// The entry of the registry for this system. On a musl system only a musl build counts.
fn binary_for_system(binaries: &Value) -> Option<&Value> {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    binary_for(binaries, os, std::env::consts::ARCH, is_musl())
}

/// The entry of the registry for the system `os` and `arch`, such as `linux` and `x86_64`.
pub fn binary_for<'a>(binaries: &'a Value, os: &str, arch: &str, musl: bool) -> Option<&'a Value> {
    let key = format!("{os}-{arch}");
    let entry = if musl {
        &binaries[format!("{key}-musl")]
    } else {
        &binaries[key]
    };
    entry["archive"].is_string().then_some(entry)
}

pub fn command_name(unix: &str) -> String {
    if cfg!(windows) {
        format!("{unix}.exe")
    } else {
        unix.to_owned()
    }
}

pub fn spawn_failure(ctx: &Ctx, program: &str, error: &std::io::Error) -> String {
    if error.kind() == ErrorKind::NotFound {
        ctx.format(ERROR_NOT_FOUND, &[("program", program)])
    } else {
        ctx.format(
            ERROR_SPAWN,
            &[("program", program), ("error", &error.to_string())],
        )
    }
}

enum CancellableError {
    Cancelled,
    Io(std::io::Error),
}

/// Runs `command` while polling `cancelled`, killing the child process group immediately when
/// cancelled so downloads and npm installs do not linger in the background.
fn run_cancellable(
    command: &mut Command,
    cancelled: &dyn Fn() -> bool,
) -> Result<std::process::Output, CancellableError> {
    if cancelled() {
        return Err(CancellableError::Cancelled);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(CancellableError::Io)?;
    let out_reader = child.stdout.take().map(|mut pipe| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });
    let err_reader = child.stderr.take().map(|mut pipe| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if cancelled() => {
                crate::acp::kill_child(&mut child);
                if let Some(t) = out_reader {
                    let _ = t.join();
                }
                if let Some(t) = err_reader {
                    let _ = t.join();
                }
                return Err(CancellableError::Cancelled);
            }
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(error) => {
                crate::acp::kill_child(&mut child);
                return Err(CancellableError::Io(error));
            }
        }
    };
    let stdout = out_reader.and_then(|t| t.join().ok()).unwrap_or_default();
    let stderr = err_reader.and_then(|t| t.join().ok()).unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn run_raw(command: &mut Command) -> std::io::Result<std::process::Output> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.stdin(Stdio::null()).output()
}

fn run(ctx: &Ctx, command: &mut Command) -> Result<std::process::Output, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    run_raw(command).map_err(|error| spawn_failure(ctx, &program, &error))
}

fn curl_command(url: &str, to: &Path, seconds: &str, limit: &str) -> Command {
    let mut command = Command::new(command_name("curl"));
    command
        .args(["--fail", "--silent", "--show-error", "--location"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--connect-timeout", "20", "--max-time", seconds])
        .args(["--max-filesize", limit])
        .arg("--output")
        .arg(to)
        .arg(url);
    command
}

fn curl(ctx: &Ctx, url: &str, to: &Path, seconds: &str, limit: &str) -> Result<(), String> {
    let output = run(ctx, &mut curl_command(url, to, seconds, limit))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

fn curl_cancellable(
    ctx: &Ctx,
    url: &str,
    to: &Path,
    seconds: &str,
    limit: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), PrepareError> {
    let mut command = curl_command(url, to, seconds, limit);
    let program = command.get_program().to_string_lossy().into_owned();
    let output = run_cancellable(&mut command, cancelled).map_err(|err| match err {
        CancellableError::Cancelled => PrepareError::Cancelled,
        CancellableError::Io(error) => PrepareError::Failed(spawn_failure(ctx, &program, &error)),
    })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(PrepareError::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

fn registry_is_fresh(path: &Path) -> bool {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.elapsed().ok())
        .is_some_and(|age| age < REGISTRY_MAX_AGE)
}

/// Downloads the registry into the cache. The cache is replaced only by a valid registry.
fn fetch_registry(ctx: &Ctx) -> Result<(), String> {
    let dir = data_dir();
    let part = dir.join(format!("registry.json.{}.part", temp_suffix()));
    let fetched = fs::create_dir_all(&dir)
        .map_err(|error| error.to_string())
        .and_then(|()| curl(ctx, REGISTRY_URL, &part, "60", REGISTRY_MAX_BYTES))
        .and_then(|()| {
            let bytes = fs::read(&part).map_err(|error| error.to_string())?;
            serde_json::from_slice::<Value>(&bytes)
                .ok()
                .filter(|value| value["agents"].is_array())
                .ok_or_else(|| "the reply is not a registry".to_owned())?;
            fs::rename(&part, dir.join("registry.json")).map_err(|error| error.to_string())
        });
    let _ = fs::remove_file(&part);
    fetched
}

/// The registry. The cached one is used when there is one, and [`refresh`] keeps it current.
pub fn registry(ctx: &Ctx, report: &dyn Fn(String)) -> Result<Value, String> {
    if let Some(value) = cached_registry() {
        return Ok(value);
    }
    report(ctx.tr(STEP_REGISTRY));
    match fetch_registry(ctx) {
        Ok(()) => cached_registry().ok_or_else(|| ctx.format(ERROR_REGISTRY, &[("error", "")])),
        Err(error) => {
            cached_registry().ok_or_else(|| ctx.format(ERROR_REGISTRY, &[("error", &error)]))
        }
    }
}

/// Downloads the icon at `url` for the agent `id`. Only a small file that starts with an svg
/// element is kept.
fn fetch_icon(ctx: &Ctx, url: &str, id: &str) -> bool {
    let Some(path) = icon_file(id) else {
        return false;
    };
    let Some(dir) = path.parent() else {
        return false;
    };
    let part = dir.join(format!("{id}.{}.part", temp_suffix()));
    let kept = fs::create_dir_all(dir).is_ok()
        && curl(ctx, url, &part, "30", &MAX_ICON_BYTES.to_string()).is_ok()
        && fs::metadata(&part).is_ok_and(|meta| meta.len() <= MAX_ICON_BYTES)
        && fs::read(&part)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .is_some_and(|text| text.trim_start().starts_with("<svg"))
        && fs::rename(&part, &path).is_ok();
    let _ = fs::remove_file(&part);
    kept
}

/// Loads the registry again when the cache is old, downloads the icons that are missing or
/// belong to a new registry, and publishes the resulting list of agents.
pub fn refresh(ctx: &Ctx) {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let path = data_dir().join("registry.json");
    let fetched = !registry_is_fresh(&path) && fetch_registry(ctx).is_ok();
    if let Some(registry) = cached_registry() {
        let mut changed = fetched;
        let selected = ctx.lock().provider.clone();
        let mut entries = listed(&registry);
        entries.sort_by_key(|entry| entry["id"] != selected);
        for agent in entries {
            let (Some(id), Some(url)) = (agent["id"].as_str(), agent["icon"].as_str()) else {
                continue;
            };
            let missing = icon_file(id).is_some_and(|file| !file.is_file());
            if (fetched || missing) && fetch_icon(ctx, url, id) {
                if id == selected {
                    publish_list(ctx, &registry);
                    changed = false;
                } else {
                    changed = true;
                }
            }
        }
        if changed {
            publish_list(ctx, &registry);
        }
    }
    RUNNING.store(false, Ordering::SeqCst);
}

fn publish_list(ctx: &Ctx, registry: &Value) {
    let list = list_from(registry);
    for chat in chats::all(ctx) {
        {
            let mut state = chat.lock();
            state.agents = with_customs(ctx, list.clone(), &state.memory);
        }
        page::touch(&chat, &[Dirty::Status, Dirty::Picker]);
    }
}

/// The SHA-256 of a file in lowercase hexadecimal, from the program of the system.
fn sha256(ctx: &Ctx, file: &Path) -> Result<String, String> {
    let tools: &[(&str, &[&str])] = if cfg!(windows) {
        &[("certutil", &["-hashfile"])]
    } else if cfg!(target_os = "macos") {
        &[("shasum", &["-a", "256"]), ("sha256sum", &[])]
    } else {
        &[("sha256sum", &[]), ("shasum", &["-a", "256"])]
    };
    for (program, args) in tools {
        let mut command = Command::new(program);
        command.args(*args).arg(file);
        if cfg!(windows) {
            command.arg("SHA256");
        }
        let output = match run(ctx, &mut command) {
            Ok(output) if output.status.success() => output,
            _ => continue,
        };
        let text = String::from_utf8_lossy(&output.stdout);
        let is_hash = |word: &str| word.len() == 64 && word.chars().all(|c| c.is_ascii_hexdigit());
        let found = text.lines().find_map(|line| {
            let first = line.split_whitespace().next().unwrap_or_default();
            let joined: String = line.split_whitespace().collect();
            [first.to_owned(), joined]
                .into_iter()
                .find(|word| is_hash(word))
        });
        if let Some(hash) = found {
            return Ok(hash.to_ascii_lowercase());
        }
    }
    Err(ctx.tr(ERROR_NO_HASH))
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(path) {
            let mut permissions = meta.permissions();
            permissions.set_mode(permissions.mode() | 0o111);
            let _ = fs::set_permissions(path, permissions);
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// The name of the folder that holds version `version` of the agent `id`.
pub fn folder_label(id: &str, version: &str) -> String {
    format!("{id}-{version}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Downloads the program of `binary` into the data folder, checks it against the checksum of
/// the registry and unpacks it. Nothing is downloaded when the folder of this version exists.
/// Without `allow_install` the program on the `PATH` is used. When the download fails, the
/// version that is already installed is used.
fn install(
    ctx: &Ctx,
    (id, version, name): (&str, &str, &str),
    binary: &Value,
    allow_install: bool,
    report: &dyn Fn(String),
    cancelled: &dyn Fn() -> bool,
) -> Result<Launch, PrepareError> {
    let (Some(url), Some(cmd)) = (binary["archive"].as_str(), binary["cmd"].as_str()) else {
        return Err(PrepareError::Failed(
            ctx.format(ERROR_NO_DOWNLOAD, &[("name", name)]),
        ));
    };
    let agents = data_dir().join("agents");
    let label = folder_label(id, version);
    let folder = agents.join(&label);
    let start = |program: PathBuf| Launch {
        program: program.to_string_lossy().into_owned(),
        args: strings(&binary["args"]),
        env: environment(&binary["env"]),
        input: String::new(),
    };
    let launch = |folder: &Path| {
        let program = folder.join(cmd.trim_start_matches("./"));
        program.is_file().then(|| start(program))
    };
    if let Some(launch) = launch(&folder) {
        return Ok(launch);
    }
    if !allow_install {
        return program_on_path(program_name(id, cmd))
            .map(start)
            .ok_or(PrepareError::NeedsInstall);
    }
    let Some(expected) = binary["sha256"]
        .as_str()
        .filter(|hash| hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
    else {
        return Err(PrepareError::Failed(
            ctx.format(ERROR_NO_CHECKSUM, &[("name", name)]),
        ));
    };
    let _installing = INSTALLING.lock().unwrap_or_else(PoisonError::into_inner);
    if cancelled() {
        return Err(PrepareError::Cancelled);
    }
    if let Some(launch) = launch(&folder) {
        return Ok(launch);
    }
    let fail = |error: String| ctx.format(ERROR_DOWNLOAD, &[("name", name), ("error", &error)]);
    let tag = temp_suffix();
    let partial = agents.join(format!("{label}.{tag}.partial"));
    let archive = agents.join(format!("{label}.{tag}.download"));
    let _ = fs::remove_dir_all(&partial);
    let result: Result<Launch, PrepareError> = (|| {
        fs::create_dir_all(&partial)
            .map_err(|error| PrepareError::Failed(fail(error.to_string())))?;
        report(ctx.format(STEP_DOWNLOAD, &[("name", name)]));
        curl_cancellable(
            ctx,
            url,
            &archive,
            DOWNLOAD_SECONDS,
            "2000000000",
            cancelled,
        )
        .map_err(|err| match err {
            PrepareError::Failed(error) => PrepareError::Failed(fail(error)),
            other => other,
        })?;
        if cancelled() {
            return Err(PrepareError::Cancelled);
        }
        report(ctx.format(STEP_VERIFY, &[("name", name)]));
        if sha256(ctx, &archive).map_err(PrepareError::Failed)? != expected.to_ascii_lowercase() {
            return Err(PrepareError::Failed(
                ctx.format(ERROR_CHECKSUM, &[("name", name)]),
            ));
        }
        report(ctx.format(STEP_UNPACK, &[("name", name)]));
        unpack(ctx, &archive, url, &partial, cmd).map_err(|error| {
            PrepareError::Failed(ctx.format(ERROR_UNPACK, &[("name", name), ("error", &error)]))
        })?;
        make_executable(&partial.join(cmd.trim_start_matches("./")));
        if fs::rename(&partial, &folder).is_err() {
            if let Some(existing) = launch(&folder) {
                return Ok(existing);
            }
            let _ = fs::remove_dir_all(&folder);
            fs::rename(&partial, &folder)
                .map_err(|error| PrepareError::Failed(fail(error.to_string())))?;
        }
        launch(&folder)
            .ok_or_else(|| PrepareError::Failed(ctx.format(ERROR_NO_BIN, &[("name", name)])))
    })();
    let _ = fs::remove_file(&archive);
    let _ = fs::remove_dir_all(&partial);
    settle(ctx, &agents, (id, &label), result, launch)
}

/// The package name without its version, such as `@scope/name` for `@scope/name@1.2.3`.
pub fn package_name(spec: &str) -> &str {
    match spec.get(1..).and_then(|rest| rest.find('@')) {
        Some(at) => &spec[..at + 1],
        None => spec,
    }
}

/// The name of the program a package provides, from the `bin` field of its manifest. A single
/// entry is taken. Among several, the one named like the last segment of the package, else the
/// first.
pub fn pick_bin(bin: &Value, package: &str) -> Option<String> {
    let last = package.rsplit('/').next().unwrap_or(package);
    match bin {
        Value::String(_) => Some(last.to_owned()),
        Value::Object(map) => map
            .contains_key(last)
            .then(|| last.to_owned())
            .or_else(|| map.keys().next().cloned()),
        _ => None,
    }
}

/// The program in `node_modules/.bin` of an npm install in `root` for `package`.
fn npm_program(root: &Path, package: &str) -> Option<PathBuf> {
    let modules = root.join("node_modules");
    package_program(&modules, &modules.join(".bin"), package)
}

/// The program of `package` when npm installed it globally into a folder of the `PATH`.
fn global_npm_program(package: &str) -> Option<PathBuf> {
    path_folders().into_iter().find_map(|dir| {
        let modules = if cfg!(windows) {
            dir.join("node_modules")
        } else {
            dir.parent()?.join("lib/node_modules")
        };
        package_program(&modules, &dir, package)
    })
}

/// The program of `package` on the `PATH`, also when something other than npm installed it.
fn installed_npm_program(package: &str) -> Option<PathBuf> {
    global_npm_program(package).or_else(|| {
        package_programs(package)
            .into_iter()
            .find_map(program_on_path)
    })
}

/// The manifest of `package` in the folder `modules`.
fn manifest(modules: &Path, package: &str) -> Option<Value> {
    let manifest = fs::read(modules.join(package).join("package.json")).ok()?;
    serde_json::from_slice(&manifest).ok()
}

/// The program in the folder `bins` that the manifest of `package` in `modules` names.
fn package_program(modules: &Path, bins: &Path, package: &str) -> Option<PathBuf> {
    let manifest = manifest(modules, package)?;
    let bin = pick_bin(&manifest["bin"], package)?;
    let program = bins.join(command_file(&bin));
    program.is_file().then_some(program)
}

fn command_file(unix: &str) -> String {
    if cfg!(windows) {
        format!("{unix}.cmd")
    } else {
        unix.to_owned()
    }
}

/// The end of a program output, at most `max` bytes.
pub fn tail(text: &str, max: usize) -> &str {
    let mut start = text.len().saturating_sub(max);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// Installs the npm package `spec` into the data folder with npm and starts the program it
/// provides. Nothing is installed when the folder of this version exists. Without
/// `allow_install` the program on the `PATH` is used. When the install fails, the version that is
/// already installed is used.
///
/// An [`Adapter`] runs the program on the `PATH` when that is new enough. A `light` install leaves
/// out the program of the package and fails when the one on the `PATH` does not fit.
fn install_npm(
    ctx: &Ctx,
    (id, version, name): (&str, &str, &str),
    spec: &str,
    entry: &Value,
    (allow_install, light): (bool, bool),
    report: &dyn Fn(String),
    cancelled: &dyn Fn() -> bool,
) -> Result<Launch, PrepareError> {
    let package = package_name(spec);
    let agents = data_dir().join("agents");
    let label = folder_label(id, version);
    let folder = agents.join(&label);
    let start = |program: PathBuf| Launch {
        program: program.to_string_lossy().into_owned(),
        args: strings(&entry["args"]),
        env: environment(&entry["env"]),
        input: String::new(),
    };
    let launch = |folder: &Path| {
        let mut launch = npm_program(folder, package).map(start)?;
        if let Some(adapter) = adapter(id).filter(|a| std::env::var_os(a.variable).is_none()) {
            match adapter.installed(folder, package) {
                Some(program) => launch.env.push((
                    adapter.variable.to_owned(),
                    program.to_string_lossy().into_owned(),
                )),
                None if !adapter.bundled(folder) => return None,
                None => {}
            }
        }
        Some(launch)
    };
    if let Some(launch) = launch(&folder) {
        return Ok(launch);
    }
    if !allow_install {
        return installed_npm_program(package)
            .filter(|_| !light)
            .map(start)
            .ok_or(PrepareError::NeedsInstall);
    }
    let _installing = INSTALLING.lock().unwrap_or_else(PoisonError::into_inner);
    if cancelled() {
        return Err(PrepareError::Cancelled);
    }
    if let Some(launch) = launch(&folder) {
        return Ok(launch);
    }
    let fail = |error: String| ctx.format(ERROR_DOWNLOAD, &[("name", name), ("error", &error)]);
    let partial = agents.join(format!("{label}.{}.partial", temp_suffix()));
    let _ = fs::remove_dir_all(&partial);
    let result: Result<Launch, PrepareError> = (|| {
        fs::create_dir_all(&partial)
            .map_err(|error| PrepareError::Failed(fail(error.to_string())))?;
        report(ctx.format(STEP_NPM, &[("name", name)]));
        let mut command = Command::new(command_file("npm"));
        command
            .args(["install", "--prefix"])
            .arg(&partial)
            .args(["--no-audit", "--no-fund", "--no-save"])
            .args(light.then_some("--omit=optional"))
            .arg(spec);
        let output = run_cancellable(&mut command, cancelled).map_err(|err| match err {
            CancellableError::Cancelled => PrepareError::Cancelled,
            CancellableError::Io(error) => {
                PrepareError::Failed(if error.kind() == ErrorKind::NotFound {
                    ctx.tr(ERROR_NO_NPM)
                } else {
                    ctx.format(
                        ERROR_SPAWN,
                        &[("program", "npm"), ("error", &error.to_string())],
                    )
                })
            }
        })?;
        if !output.status.success() {
            let errors = String::from_utf8_lossy(&output.stderr);
            return Err(PrepareError::Failed(fail(
                tail(&errors, 600).trim().to_owned(),
            )));
        }
        let no_bin = || PrepareError::Failed(ctx.format(ERROR_NO_BIN, &[("name", name)]));
        launch(&partial).ok_or_else(no_bin)?;
        if fs::rename(&partial, &folder).is_err() {
            if let Some(existing) = launch(&folder) {
                return Ok(existing);
            }
            let _ = fs::remove_dir_all(&folder);
            fs::rename(&partial, &folder)
                .map_err(|error| PrepareError::Failed(fail(error.to_string())))?;
        }
        launch(&folder).ok_or_else(no_bin)
    })();
    let _ = fs::remove_dir_all(&partial);
    if light && result.is_err() {
        return result;
    }
    settle(ctx, &agents, (id, &label), result, launch)
}

fn unpack(ctx: &Ctx, archive: &Path, url: &str, into: &Path, cmd: &str) -> Result<(), String> {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    let packed = [".zip", ".tar.gz", ".tgz", ".tar.bz2", ".tbz2"]
        .iter()
        .any(|suffix| path.ends_with(suffix));
    if !packed {
        let target: PathBuf = into.join(cmd.trim_start_matches("./"));
        return fs::copy(archive, target)
            .map(|_| ())
            .map_err(|error| error.to_string());
    }
    let output = run(
        ctx,
        Command::new("tar")
            .arg("-xf")
            .arg(archive)
            .arg("-C")
            .arg(into),
    )?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// Handles the end of an install of the agent `id` into the folder `label`. A new version
/// replaces the other ones that no chat runs. After a failure an installed version that `launch`
/// can start is used.
fn settle(
    ctx: &Ctx,
    agents: &Path,
    (id, label): (&str, &str),
    result: Result<Launch, PrepareError>,
    launch: impl Fn(&Path) -> Option<Launch>,
) -> Result<Launch, PrepareError> {
    let result = match result {
        Ok(done) => Ok(done),
        Err(PrepareError::Failed(error)) => Err(error),
        Err(other) => return Err(other),
    };
    let prefix = format!("{id}-");
    let mut others = fs::read_dir(agents)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name != label
                && !name.ends_with(".partial")
                && !name.ends_with(".download")
                && name
                    .strip_prefix(&prefix)
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        })
        .map(|entry| entry.path())
        .filter(|path| path.is_dir());
    match result {
        Ok(done) => {
            let chats = chats::all(ctx);
            for path in others {
                let used = chats.iter().any(|chat| {
                    let state = chat.lock();
                    let launch = state.launch.as_ref();
                    launch.is_some_and(|launch| Path::new(&launch.program).starts_with(&path))
                });
                if !used {
                    let _ = fs::remove_dir_all(path);
                }
            }
            Ok(done)
        }
        Err(error) => others
            .find_map(|path| launch(&path))
            .ok_or(PrepareError::Failed(error)),
    }
}

/// The command line a user runs in a terminal for a terminal sign-in method: the program and
/// arguments of the launch followed by the arguments of the method.
pub fn command_line(launch: &Launch, extra: &[String]) -> String {
    let quote = |word: &str| {
        if word.is_empty()
            || word.contains(|c: char| c.is_whitespace() || "\"'$&|;<>()`\\".contains(c))
        {
            format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
        } else {
            word.to_owned()
        }
    };
    std::iter::once(&launch.program)
        .chain(&launch.args)
        .chain(extra)
        .map(|word| quote(word))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_install_asks_only_for_uncached_local_agents() {
        let local = Workspace::local("/tmp/project");
        let remote = Workspace {
            path: "/tmp/project".to_owned(),
            host: Some("devbox".to_owned()),
        };
        let uncached = AgentInfo {
            id: "demo-agent".to_owned(),
            name: "Demo".to_owned(),
            description: String::new(),
            icon: FALLBACK_ICON.to_owned(),
            family: None,
            source: Source::Download {
                folder: "nonexistent-demo-agent-0.0.0".to_owned(),
                cmd: "./demo".to_owned(),
                package: None,
            },
        };
        assert!(needs_install(&uncached, &local));
        assert!(!needs_install(&uncached, &remote));

        let custom = AgentInfo {
            id: CUSTOM.to_owned(),
            name: "Custom".to_owned(),
            description: String::new(),
            icon: FALLBACK_ICON.to_owned(),
            family: None,
            source: Source::Unknown,
        };
        assert!(!needs_install(&custom, &local));
    }

    #[test]
    fn run_cancellable_stops_before_spawning_when_already_cancelled() {
        let mut cmd = Command::new("nonexistent-command-should-not-spawn");
        assert!(matches!(
            run_cancellable(&mut cmd, &|| true),
            Err(CancellableError::Cancelled)
        ));
    }

    #[test]
    fn custom_agent_env_lines_become_launch_variables() {
        let custom = Custom {
            id: "custom:test".to_owned(),
            name: String::new(),
            command: "demo-agent".to_owned(),
            args: "--serve\n\n--verbose".to_owned(),
            env: "DEMO_API_KEY = secret=value\nDEMO_REGION=internal\n\n NOT A VAR=x\nmissing\nexport FOO=bar\n=skip\nEMPTY=\n".to_owned(),
        };
        let launch = custom_launch(&custom);
        assert_eq!(launch.program, "demo-agent");
        assert_eq!(launch.args, ["--serve", "--verbose"]);
        assert_eq!(
            launch.env,
            [
                ("DEMO_API_KEY".to_owned(), "secret=value".to_owned()),
                ("DEMO_REGION".to_owned(), "internal".to_owned()),
                ("EMPTY".to_owned(), String::new()),
            ]
        );
    }

    #[test]
    fn later_env_lines_override_earlier_ones() {
        let env = custom_env("A=1\nA=2\nB=3");
        assert_eq!(
            env,
            [
                ("A".to_owned(), "2".to_owned()),
                ("B".to_owned(), "3".to_owned())
            ]
        );
    }
}
