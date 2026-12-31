//! The data folders of the plugin and the choices it remembers between runs.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::agents::CUSTOM;

/// A suffix that keeps temporary files of concurrent windows and threads apart.
pub(crate) fn temp_suffix() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{}.{}.{}", std::process::id(), nanos, seq)
}

/// Writes a file that only the user can read on Unix.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())
}

/// The folder for downloaded agents, the registry cache and the remembered choices. It belongs
/// to the user, because an update of the plugin replaces the plugin folder.
pub fn data_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache"))
    };
    base.unwrap_or_else(std::env::temp_dir).join("winc-agent")
}

/// The folder for the icons of the agents. It lies in the plugin folder, the working directory
/// of the process, because pages name icons by a path relative to it.
pub fn icon_dir() -> PathBuf {
    PathBuf::from(".winc-agents/icons")
}

/// The most sessions kept for each agent.
const MAX_SESSIONS: usize = 50;

/// A session this plugin started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub id: String,
    pub agent: String,
    /// The folder of the session, see [`crate::state::Workspace::key`].
    pub workspace: String,
    pub title: String,
    /// Seconds since the Unix epoch.
    pub time: i64,
}

/// An agent that a command of the user starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Custom {
    /// The id of the agent, which a new name or command does not change.
    pub id: String,
    pub name: String,
    pub command: String,
    /// The arguments, one per line.
    pub args: String,
    /// Environment variables, one `NAME=VALUE` per line.
    pub env: String,
}

impl Custom {
    /// The name the user gave the agent, else the file name of its command.
    pub fn label(&self) -> String {
        if self.name.is_empty() {
            crate::actions::name_of(&self.command)
        } else {
            self.name.clone()
        }
    }
}

/// A tab that was open in the agent panel for a workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTab {
    pub agent: String,
    pub session: String,
    pub title: String,
}

/// The open tabs remembered for one workspace, with the active tab index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenTabs {
    pub tabs: Vec<OpenTab>,
    pub active: usize,
}

/// The provider last chosen, the custom agents and the values chosen for each
/// provider's session options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Memory {
    pub provider: Option<String>,
    pub customs: Vec<Custom>,
    choices: BTreeMap<String, BTreeMap<String, String>>,
    /// The sessions started by this plugin, newest first.
    pub sessions: Vec<Saved>,
    /// The agents for which each MCP server is switched off. [`ALL_AGENTS`] stands for all.
    mcp_off: BTreeMap<String, BTreeSet<String>>,
    /// The names that the user gave sessions, by agent and session.
    names: BTreeMap<String, BTreeMap<String, String>>,
    /// Open chat tabs per workspace key, restored on next startup.
    pub open_tabs: BTreeMap<String, OpenTabs>,
}

const ALL_AGENTS: &str = "*";

impl Memory {
    /// The stored values, or `None` when the file cannot be read.
    pub fn load() -> Option<Self> {
        let bytes = fs::read(data_dir().join("state.json")).ok()?;
        let value = serde_json::from_slice::<Value>(&bytes).ok()?;
        let texts = |key: &str| -> BTreeMap<String, BTreeMap<String, String>> {
            let agents = value[key].as_object().into_iter().flatten();
            agents
                .map(|(agent, map)| {
                    let map = map.as_object().into_iter().flatten();
                    let map = map.filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())));
                    (agent.clone(), map.collect())
                })
                .collect()
        };
        let sessions = value["sessions"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let text = |key: &str| item[key].as_str().map(str::to_owned);
                        Some(Saved {
                            id: text("id")?,
                            agent: text("agent")?,
                            workspace: text("workspace")?,
                            title: text("title").unwrap_or_default(),
                            time: item["time"].as_i64().unwrap_or_default(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let custom = |item: &Value, id: &str| {
            let text = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
            Custom {
                id: item["id"].as_str().unwrap_or(id).to_owned(),
                name: text("name"),
                command: text("command"),
                args: text("args"),
                env: text("env"),
            }
        };
        // A file without a list holds at most one custom agent.
        let mut customs: Vec<Custom> = match value["customs"].as_array() {
            Some(items) => items.iter().map(|item| custom(item, "")).collect(),
            None => vec![custom(&value["custom"], CUSTOM)],
        };
        customs.retain(|custom| !custom.id.is_empty() && !custom.command.trim().is_empty());
        let off = value["mcpOff"].as_object().into_iter().flatten();
        let mcp_off = off
            .map(|(name, ids)| {
                let ids = crate::agents::strings(ids).into_iter().collect();
                (name.clone(), ids)
            })
            .collect();
        let open_tabs = value["openTabs"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(workspace, entry)| {
                let tabs: Vec<OpenTab> = entry["tabs"]
                    .as_array()?
                    .iter()
                    .filter_map(|tab| {
                        let agent = tab["agent"].as_str()?.to_owned();
                        let session = tab["session"].as_str()?.to_owned();
                        if agent.is_empty() || session.is_empty() {
                            return None;
                        }
                        let title = tab["title"].as_str().unwrap_or_default().to_owned();
                        Some(OpenTab {
                            agent,
                            session,
                            title,
                        })
                    })
                    .collect();
                if tabs.is_empty() {
                    return None;
                }
                let active = (entry["active"].as_u64().unwrap_or(0) as usize)
                    .min(tabs.len().saturating_sub(1));
                Some((workspace.clone(), OpenTabs { tabs, active }))
            })
            .collect();
        Some(Self {
            mcp_off,
            open_tabs,
            provider: value["provider"].as_str().map(str::to_owned),
            customs,
            choices: texts("choices"),
            names: texts("names"),
            sessions,
        })
    }

    /// Applies `change` to the stored values, which another window may have saved, and saves
    /// them. The values in memory are used when the file cannot be read.
    pub fn update(&mut self, change: impl FnOnce(&mut Self)) {
        static SAVING: Mutex<()> = Mutex::new(());
        let _guard = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(stored) = Self::load() {
            *self = stored;
        }
        change(self);
        self.save();
    }

    fn save(&self) {
        let open_tabs: Map<String, Value> = self
            .open_tabs
            .iter()
            .filter(|(_, entry)| !entry.tabs.is_empty())
            .map(|(workspace, entry)| {
                let tabs: Vec<Value> = entry
                    .tabs
                    .iter()
                    .map(|tab| {
                        json!({
                            "agent": tab.agent,
                            "session": tab.session,
                            "title": tab.title,
                        })
                    })
                    .collect();
                (
                    workspace.clone(),
                    json!({
                        "active": entry.active.min(tabs.len().saturating_sub(1)),
                        "tabs": tabs,
                    }),
                )
            })
            .collect();
        let value = json!({
            "provider": self.provider,
            "customs": self.customs.iter().map(|custom| json!({
                "id": custom.id,
                "name": custom.name,
                "command": custom.command,
                "args": custom.args,
                "env": custom.env,
            })).collect::<Vec<_>>(),
            "choices": self.choices,
            "names": self.names,
            "mcpOff": self.mcp_off,
            "openTabs": open_tabs,
            "sessions": self.sessions.iter().map(|saved| json!({
                "id": saved.id,
                "agent": saved.agent,
                "workspace": saved.workspace,
                "title": saved.title,
                "time": saved.time,
            })).collect::<Vec<_>>(),
        });
        let dir = data_dir();
        let part = dir.join(format!("state.json.{}.part", temp_suffix()));
        if fs::create_dir_all(&dir).is_ok() && write_private(&part, &value.to_string()).is_ok() {
            if fs::rename(&part, dir.join("state.json")).is_err() {
                let _ = fs::remove_file(&part);
            }
        } else {
            let _ = fs::remove_file(&part);
        }
    }

    pub fn custom(&self, id: &str) -> Option<&Custom> {
        self.customs.iter().find(|custom| custom.id == id)
    }

    /// Stores a custom agent in the place of the one with the same id, else as the last.
    pub fn save_custom(&mut self, custom: Custom) {
        match self.customs.iter_mut().find(|known| known.id == custom.id) {
            Some(known) => *known = custom,
            None => self.customs.push(custom),
        }
    }

    /// Forgets a custom agent with its sessions and choices.
    pub fn remove_custom(&mut self, id: &str) {
        self.customs.retain(|custom| custom.id != id);
        self.sessions.retain(|saved| saved.agent != id);
        self.choices.remove(id);
        self.names.remove(id);
        self.provider.take_if(|provider| provider == id);
        self.open_tabs.retain(|_, entry| {
            entry.tabs.retain(|tab| tab.agent != id);
            if entry.tabs.is_empty() {
                false
            } else {
                entry.active = entry.active.min(entry.tabs.len() - 1);
                true
            }
        });
    }

    /// Saves the open chat tabs for `workspace`, or removes the entry when empty.
    pub fn set_open_tabs(&mut self, workspace: &str, open: OpenTabs) {
        if open.tabs.is_empty() {
            self.open_tabs.remove(workspace);
        } else {
            self.open_tabs.insert(workspace.to_owned(), open);
        }
    }

    /// Forgets a session of an agent.
    pub fn remove_session(&mut self, agent: &str, id: &str) {
        self.sessions
            .retain(|saved| saved.agent != agent || saved.id != id);
        self.set_name(agent, id, None);
    }

    /// The name that the user gave a session.
    pub fn name(&self, agent: &str, id: &str) -> Option<&str> {
        self.names.get(agent)?.get(id).map(String::as_str)
    }

    /// Names a session, or takes its name away.
    pub fn set_name(&mut self, agent: &str, id: &str, name: Option<String>) {
        let names = self.names.entry(agent.to_owned()).or_default();
        match name {
            Some(name) => names.insert(id.to_owned(), name),
            None => names.remove(id),
        };
        if names.is_empty() {
            self.names.remove(agent);
        }
    }

    /// Whether an MCP server is switched off for every agent.
    pub fn mcp_off_for_all(&self, server: &str) -> bool {
        (self.mcp_off.get(server)).is_some_and(|ids| ids.contains(ALL_AGENTS))
    }

    /// Whether an agent gets an MCP server.
    pub fn mcp_on(&self, server: &str, agent: &str) -> bool {
        (self.mcp_off.get(server))
            .is_none_or(|ids| !ids.contains(ALL_AGENTS) && !ids.contains(agent))
    }

    /// Switches an MCP server on or off for an agent, for all when there is none.
    pub fn switch_mcp(&mut self, server: &str, agent: Option<&str>, on: bool) {
        let ids = self.mcp_off.entry(server.to_owned()).or_default();
        let agent = agent.unwrap_or(ALL_AGENTS);
        if on {
            ids.remove(agent);
        } else {
            ids.insert(agent.to_owned());
        }
        if ids.is_empty() {
            self.mcp_off.remove(server);
        }
    }

    pub fn choice(&self, provider: &str, option: &str) -> Option<&str> {
        self.choices.get(provider)?.get(option).map(String::as_str)
    }

    pub fn remember(&mut self, provider: &str, option: &str, value: &str) {
        self.choices
            .entry(provider.to_owned())
            .or_default()
            .insert(option.to_owned(), value.to_owned());
    }

    /// Records a session, replacing the entry with the same id. Each agent keeps its newest
    /// [`MAX_SESSIONS`].
    pub fn record_session(&mut self, saved: Saved) {
        self.sessions
            .retain(|known| !(known.agent == saved.agent && known.id == saved.id));
        let agent = saved.agent.clone();
        self.sessions.insert(0, saved);
        self.sessions
            .sort_by_key(|known| std::cmp::Reverse(known.time));
        let mut kept = 0;
        self.sessions.retain(|known| {
            if known.agent != agent {
                return true;
            }
            kept += 1;
            kept <= MAX_SESSIONS
        });
    }
}
