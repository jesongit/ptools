use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const PROTOCOL_VERSION: u32 = 1;
pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub runtime: Runtime,
    #[serde(default)]
    pub executable: Option<String>,
    #[serde(default)]
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub actions: Vec<PluginAction>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginAction {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub hotkey: Option<String>,
}

/// Host-internal helper actions are identified by a fixed id prefix rather than a
/// manifest flag, so a plugin manifest that declares them stays readable by an older
/// host (whose strict deserializer would reject an unknown field and abort the upgrade).
/// They are dispatchable but never shown as launcher entries or offered for hotkeys.
pub fn action_is_internal(id: &str) -> bool {
    id.starts_with("history_")
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Runtime {
    Config,
    Executable,
    Interactive,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    pub target: Target,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Path { path: String },
    Url { url: String },
    App { app_id: String },
    System { id: String },
    Plugin { action: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IndexRequest {
    pub protocol_version: u32,
    pub operation: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IndexResponse {
    pub protocol_version: u32,
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Cache {
    #[serde(default)]
    pub plugins: BTreeMap<String, Vec<Entry>>,
    #[serde(default)]
    pub updated_at: u64,
}

/// Retained to recognize pre-0.4 settings only. Never requested by the updater.
pub const PRIMARY_UPDATE_API: &str =
    "https://git.posase.net/api/v1/repos/posase/ptools/releases/latest";
/// Previous default. Installed settings that still carry exactly this value are migrated
/// to [`PRIMARY_UPDATE_API`] on load; any other value is left untouched.
pub const LEGACY_LAN_UPDATE_API: &str =
    "http://192.168.31.10:13000/api/v1/repos/posase/ptools/releases/latest";
const LEGACY_GITHUB_API: &str = "https://api.github.com/repos/jesongit/ptools/releases/latest";

fn builtin_lan(value: &str) -> bool {
    matches!(value, PRIMARY_UPDATE_API | LEGACY_LAN_UPDATE_API)
}

fn builtin_github(value: &str) -> bool {
    value == LEGACY_GITHUB_API
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherPosition {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hotkey: String,
    pub command_hotkey: String,
    pub calculator_history: Vec<String>,
    pub calculator_grouping: bool,
    /// Last user-dragged launcher origin in physical desktop coordinates.
    pub launcher_position: Option<LauncherPosition>,
    pub disabled_plugins: BTreeSet<String>,
    pub usage: BTreeMap<String, Usage>,
    #[serde(default)]
    pub plugin_hotkeys: BTreeMap<String, String>,
    pub auto_update_check: bool,
    pub manual_plugin_updates: BTreeSet<String>,
    /// Legacy source preferences. Preserve custom values until the user opts in.
    #[serde(skip_serializing_if = "builtin_lan")]
    pub update_lan_api: String,
    #[serde(skip_serializing_if = "builtin_github")]
    pub update_github_api: String,
}

impl Settings {
    /// Apply forward migrations for values that were the built-in default at the time.
    pub fn migrated(mut self) -> Self {
        if self.update_lan_api == LEGACY_LAN_UPDATE_API {
            self.update_lan_api = PRIMARY_UPDATE_API.into();
        }
        self
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: "Alt+Space".into(),
            command_hotkey: String::new(),
            calculator_history: vec![],
            calculator_grouping: false,
            launcher_position: None,
            disabled_plugins: BTreeSet::new(),
            usage: BTreeMap::new(),
            plugin_hotkeys: BTreeMap::new(),
            auto_update_check: true,
            manual_plugin_updates: BTreeSet::new(),
            update_lan_api: PRIMARY_UPDATE_API.into(),
            update_github_api: LEGACY_GITHUB_API.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launcher_position_defaults_for_existing_settings_and_round_trips_negative_coordinates() {
        let old: Settings = serde_json::from_str(r#"{"hotkey":"Ctrl+Space","calculator_history":["1+2"]}"#).unwrap();
        assert_eq!(old.launcher_position, None);
        assert_eq!(old.hotkey, "Ctrl+Space");
        assert_eq!(old.calculator_history, ["1+2"]);
        let saved = Settings {
            launcher_position: Some(LauncherPosition { x: -1600, y: 240 }),
            ..old
        };
        let loaded: Settings = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(loaded.launcher_position, saved.launcher_position);
        assert_eq!(loaded.hotkey, "Ctrl+Space");
        assert_eq!(loaded.calculator_history, ["1+2"]);
    }

    #[test]
    fn only_the_legacy_lan_default_migrates_to_the_public_primary_source() {
        let settings = Settings {
            update_lan_api: LEGACY_LAN_UPDATE_API.into(),
            ..Default::default()
        }
        .migrated();
        assert_eq!(settings.update_lan_api, PRIMARY_UPDATE_API);
        let custom = Settings {
            update_lan_api: "http://forge.internal/api/v1/repos/x/y/releases/latest".into(),
            ..Default::default()
        }
        .migrated();
        assert_eq!(
            custom.update_lan_api,
            "http://forge.internal/api/v1/repos/x/y/releases/latest"
        );
        // Round trip like a settings.json on disk.
        let on_disk = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!on_disk.contains("update_lan_api"));
        assert!(!on_disk.contains("update_github_api"));
        assert!(serde_json::to_string(&custom).unwrap().contains("forge.internal"));
        let loaded: Settings = serde_json::from_str(&on_disk).unwrap();
        assert_eq!(loaded.update_lan_api, PRIMARY_UPDATE_API);
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Usage {
    pub count: u32,
    pub last_used: u64,
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn validate_entry(entry: &Entry) -> Result<()> {
    if entry.id.is_empty()
        || entry.id.len() > 1024
        || entry.title.trim().is_empty()
        || entry.title.len() > 1024
    {
        return Err("条目 ID 或名称为空或过长".into());
    }
    if entry.subtitle.len() > 8192
        || entry.keywords.len() > 64
        || entry.keywords.iter().any(|x| x.len() > 1024)
    {
        return Err("条目描述或关键词过长".into());
    }
    let target = match &entry.target {
        Target::Path { path } => {
            if !std::path::Path::new(path).is_absolute() {
                return Err("启动路径必须是绝对路径".into());
            }
            path
        }
        Target::Url { url } => {
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                return Err("网址只支持 http/https".into());
            }
            url
        }
        Target::App { app_id } => {
            if app_id.is_empty() || app_id.contains(['/', '\\', '"', '\r', '\n']) {
                return Err("无效的应用标识".into());
            }
            app_id
        }
        Target::Plugin { action } => {
            if action.is_empty()
                || action.len() > 64
                || !action
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err("无效的插件动作".into());
            }
            action
        }
        Target::System { id } => {
            if crate::system_command(id).is_none() {
                return Err("未知的 Windows 系统入口".into());
            }
            id
        }
    };
    if target.is_empty() || target.len() > 32760 || target.contains('\0') {
        return Err("无效的启动目标".into());
    }
    Ok(())
}
