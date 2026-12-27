//! The data folders of the plugin and the choices it remembers between runs.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

/// A suffix that keeps temporary files of concurrent windows and threads apart.
pub(crate) fn temp_suffix() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{}.{}.{}", std::process::id(), nanos, seq)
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

/// The provider last chosen, the command of the custom agent and the values chosen for each
/// provider's session options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Memory {
    pub provider: Option<String>,
    pub custom_command: String,
    /// The arguments of the custom command, one per line.
    pub custom_args: String,
    choices: BTreeMap<String, BTreeMap<String, String>>,
    /// The sessions started by this plugin, newest first.
    pub sessions: Vec<Saved>,
}

impl Memory {
    /// The stored values, or `None` when the file cannot be read.
    pub fn load() -> Option<Self> {
        let bytes = fs::read(data_dir().join("state.json")).ok()?;
        let value = serde_json::from_slice::<Value>(&bytes).ok()?;
        let choices = value["choices"]
            .as_object()
            .map(|providers| {
                providers
                    .iter()
                    .map(|(provider, options)| {
                        let options = options.as_object().map_or_else(BTreeMap::new, |map| {
                            map.iter()
                                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                                .collect()
                        });
                        (provider.clone(), options)
                    })
                    .collect()
            })
            .unwrap_or_default();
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
        let custom = |key: &str| value["custom"][key].as_str().unwrap_or_default().to_owned();
        Some(Self {
            provider: value["provider"].as_str().map(str::to_owned),
            custom_command: custom("command"),
            custom_args: custom("args"),
            choices,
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
        let choices: Map<String, Value> = self
            .choices
            .iter()
            .map(|(provider, options)| (provider.clone(), json!(options)))
            .collect();
        let value = json!({
            "provider": self.provider,
            "custom": {"command": self.custom_command, "args": self.custom_args},
            "choices": choices,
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
        if fs::create_dir_all(&dir).is_ok() && fs::write(&part, value.to_string()).is_ok() {
            if fs::rename(&part, dir.join("state.json")).is_err() {
                let _ = fs::remove_file(&part);
            }
        } else {
            let _ = fs::remove_file(&part);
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
