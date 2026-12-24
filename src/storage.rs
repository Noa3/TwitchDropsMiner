//! Everything that's kept on the disk, including the import of files from the Python version.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::i18n;
use crate::planner::PriorityMode;

/// Finds the folder for persistent files.
///
/// Files that already exist next to the executable are used from there, which allows for
/// a portable setup, and takes over the files when updating from the Python version.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = env::var_os("TDM_DATA_DIR").filter(|dir| !dir.is_empty()) {
        return dir.into();
    }
    // the executable of an AppImage is located inside of a temporary mount
    let executable = env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| env::current_exe().ok());
    if let Some(folder) = executable.as_deref().and_then(Path::parent)
        && ["settings.json", "session.json", "cookies.jar"].iter().any(|f| folder.join(f).exists())
    {
        return folder.to_owned();
    }
    dirs::data_local_dir().unwrap_or_else(env::temp_dir).join("TwitchDropsMiner")
}

/// Replaces a file in a way that leaves either the old or the new content after a power loss.
fn write_file(path: &Path, content: &[u8], private: bool) -> io::Result<()> {
    let new_path = path.with_added_extension("new");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options.open(&new_path)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    fs::rename(new_path, path)
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    pub dark_mode: bool,
    pub priority: Vec<String>,
    pub exclude: BTreeSet<String>,
    pub priority_mode: PriorityMode,
    pub proxy: String,
    pub autostart_tray: bool,
    pub close_to_tray: bool,
    pub tray_notifications: bool,
    pub campaign_notifications: bool,
    pub check_updates: bool,
    /// Mine games on the priority list, no matter if Twitch says that the account is linked.
    pub mine_unlinked: bool,
    pub enable_badges_emotes: bool,
    pub available_drops_check: bool,
    /// Multiplies all timeouts, from 1 to 6.
    pub connection_quality: u8,
    pub window_size: Option<(f32, f32)>,
    pub window_position: Option<(f32, f32)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: i18n::DEFAULT.to_owned(),
            dark_mode: true,
            priority: Vec::new(),
            exclude: BTreeSet::new(),
            priority_mode: PriorityMode::default(),
            proxy: String::new(),
            autostart_tray: false,
            close_to_tray: false,
            tray_notifications: true,
            campaign_notifications: true,
            check_updates: true,
            mine_unlinked: false,
            enable_badges_emotes: false,
            available_drops_check: false,
            connection_quality: 1,
            window_size: None,
            window_position: None,
        }
    }
}

/// The Python version wraps some values into {"__type": ..., "data": ...}.
fn unwrap_python(value: Value) -> (Value, bool) {
    match value {
        Value::Object(mut map) if map.contains_key("__type") => {
            let data = map.remove("data").unwrap_or_default();
            let data = match (map["__type"].as_str(), data.as_u64()) {
                (Some("PriorityMode"), Some(1)) => "ending_soonest".into(),
                (Some("PriorityMode"), Some(2)) => "low_availability".into(),
                (Some("PriorityMode"), _) => "priority_only".into(),
                _ => data,
            };
            (data, true)
        }
        Value::Object(map) => {
            let mut found = false;
            let map = map
                .into_iter()
                .map(|(key, value)| {
                    let (value, wrapped) = unwrap_python(value);
                    found |= wrapped;
                    (key, value)
                })
                .collect();
            (Value::Object(map), found)
        }
        value => (value, false),
    }
}

impl Settings {
    /// Takes over every value that can be used, so that a single bad one doesn't reset the rest.
    fn from_value(value: Value) -> Self {
        let mut merged = serde_json::to_value(Self::default()).expect("settings are valid JSON");
        if let Value::Object(map) = value {
            for (key, value) in map {
                let mut attempt = merged.clone();
                attempt[&key] = value;
                if serde_json::from_value::<Self>(attempt.clone()).is_ok() {
                    merged = attempt;
                }
            }
        }
        serde_json::from_value(merged).unwrap_or_default()
    }

    /// Loads the settings, or the last working copy of them if the file is damaged.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("settings.json");
        let backup = path.with_added_extension("bak");
        let Some(value) = read_json::<Value>(&path).filter(Value::is_object) else {
            if path.exists() {
                log::warn!("The settings file is damaged, using the last working copy");
                let _ = fs::rename(&path, path.with_added_extension("damaged"));
            }
            return read_json(&backup).map(Self::from_value).unwrap_or_default();
        };
        let (value, from_python) = unwrap_python(value);
        let copy = if from_python { dir.join("settings.python.json") } else { backup };
        let _ = fs::copy(&path, copy);
        Self::from_value(value)
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        write_file(&dir.join("settings.json"), &serde_json::to_vec_pretty(self)?, false)
    }
}

/// IDs of all campaigns from the last time, to find out which ones are new.
pub fn load_known_campaigns(dir: &Path) -> Option<BTreeSet<String>> {
    read_json(&dir.join("campaigns.json"))
}

pub fn save_known_campaigns(dir: &Path, ids: &BTreeSet<String>) -> io::Result<()> {
    write_file(&dir.join("campaigns.json"), &serde_json::to_vec(ids)?, false)
}

/// The login. Whoever has this file, has access to the account.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub access_token: Option<String>,
    pub device_id: Option<String>,
}

impl Session {
    pub fn load(dir: &Path) -> Self {
        read_json(&dir.join("session.json"))
            .or_else(|| Self::from_cookies(&read_json(&dir.join("cookies.jar"))?))
            .unwrap_or_default()
    }

    /// Reads the cookies stored by the Python version: {"domain|path": {"name": {"value": ...}}}
    fn from_cookies(cookies: &Value) -> Option<Self> {
        let find = |name: &str| {
            let value = |cookies: &Value| cookies[name]["value"].as_str().map(str::to_owned);
            cookies.as_object()?.values().find_map(value).filter(|value| !value.is_empty())
        };
        Some(Self { access_token: find("auth-token"), device_id: find("unique_id") })
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        write_file(&dir.join("session.json"), &serde_json::to_vec_pretty(self)?, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn saved(content: &[u8]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("settings.json"), content).unwrap();
        dir
    }

    #[test]
    fn imports_the_settings_of_the_python_version() {
        let old = json!({
            "language": "Deutsch", "dark_mode": false, "priority": ["Warframe", "SMITE"],
            "exclude": {"__type": "set", "data": ["Madden"]},
            "priority_mode": {"__type": "PriorityMode", "data": 1},
            "proxy": {"__type": "URL", "data": "http://a:1"}, "unknown": 5,
        });
        let dir = saved(old.to_string().as_bytes());
        let settings = Settings::load(dir.path());
        assert_eq!(settings.priority, ["Warframe", "SMITE"]);
        assert!(settings.exclude.contains("Madden"));
        assert_eq!(settings.priority_mode, PriorityMode::EndingSoonest);
        assert_eq!((settings.proxy.as_str(), settings.dark_mode), ("http://a:1", false));
        // the original stays available, in case somebody wants to go back
        settings.save(dir.path()).unwrap();
        let copy: Value = read_json(&dir.path().join("settings.python.json")).unwrap();
        assert_eq!(copy, old);
        assert_eq!(Settings::load(dir.path()), settings);
    }

    #[test]
    fn damaged_settings_are_restored() {
        let good = Settings { priority: vec!["Warframe".into()], ..Settings::default() };
        for damaged in [&b""[..], &[0; 64], b"{\"priority\": [\"War", b"[]"] {
            let dir = tempfile::tempdir().unwrap();
            good.save(dir.path()).unwrap();
            assert_eq!(Settings::load(dir.path()), good);
            fs::write(dir.path().join("settings.json"), damaged).unwrap();
            assert_eq!(Settings::load(dir.path()), good);
        }
        assert_eq!(Settings::load(saved(b"").path()), Settings::default());
    }

    #[test]
    fn a_bad_value_does_not_reset_the_others() {
        let dir = saved(br#"{"dark_mode": "yes", "priority": ["Warframe"]}"#);
        let settings = Settings::load(dir.path());
        assert_eq!(settings.priority, ["Warframe"]);
        assert_eq!(settings.dark_mode, Settings::default().dark_mode);
    }

    #[test]
    fn imports_the_login_of_the_python_version() {
        let dir = tempfile::tempdir().unwrap();
        let cookies = json!({
            "twitch.tv|/": {"unique_id": {"key": "unique_id", "value": "device"}},
            "www.twitch.tv|/": {"auth-token": {"key": "auth-token", "value": "token"}},
        });
        fs::write(dir.path().join("cookies.jar"), cookies.to_string()).unwrap();
        let session = Session::load(dir.path());
        assert_eq!(session.access_token.as_deref(), Some("token"));
        assert_eq!(session.device_id.as_deref(), Some("device"));
        // after logging out, the old login must not come back
        Session::default().save(dir.path()).unwrap();
        assert_eq!(Session::load(dir.path()), Session::default());
    }

    #[cfg(unix)]
    #[test]
    fn the_login_is_only_readable_by_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        Session::default().save(dir.path()).unwrap();
        let mode = fs::metadata(dir.path().join("session.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
