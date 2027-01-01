use crate::model::DisplayInfo;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub open_lid_clamshell: bool,
    pub confirm_enabled: bool,
    pub launch_at_login: bool,
    pub hide_to_tray_on_close: bool,
    pub restore_on_quit: bool,
    pub debounce_ms: u64,
    pub wake_settle_ms: u64,
    #[serde(default = "default_restore_hotkey")]
    pub restore_hotkey: String,
    #[serde(default = "default_profile_hotkey")]
    pub profile_hotkey: String,
}

pub fn default_profile_hotkey() -> String {
    "Option+P".to_string()
}

pub fn default_restore_hotkey() -> String {
    "Cmd+Option+Shift+R".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            open_lid_clamshell: false,
            confirm_enabled: true,
            launch_at_login: true,
            hide_to_tray_on_close: true,
            restore_on_quit: true,
            debounce_ms: 350,
            wake_settle_ms: 1500,
            restore_hotkey: default_restore_hotkey(),
            profile_hotkey: default_profile_hotkey(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AppState {
    pub last_builtin_uuid: Option<String>,
    #[serde(default)]
    pub last_builtin_cg_id: Option<u32>,
    pub disabled_display_uuids: Vec<String>,
    pub active_profile_id: Option<String>,
    #[serde(default)]
    pub known_displays: Vec<DisplayInfo>,
}

/// Returns `~/Library/Application Support/DisplayControl` on macOS (or temp/XDG fallback).
pub fn default_data_dir() -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| {
        if cfg!(windows) {
            std::env::var_os("USERPROFILE")
        } else {
            None
        }
    });
    if let Some(home) = home {
        let base = PathBuf::from(home);
        #[cfg(target_os = "macos")]
        {
            return base
                .join("Library")
                .join("Application Support")
                .join("DisplayControl");
        }
        #[cfg(not(target_os = "macos"))]
        {
            return base.join(".config").join("displaycontrol");
        }
    }
    std::env::temp_dir().join("displaycontrol")
}

/// Atomically writes JSON using temp file + fsync + rename so power loss or crashes
/// cannot corrupt `state.json` or `settings.json`.
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(value)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    {
        let mut file = File::create(&tmp_path)?;
        file.write_all(&data)?;
        file.sync_all()?;
    }

    fs::rename(&tmp_path, path)?;
    Ok(())
}

/// Reads JSON from disk, falling back to `T::default()` if missing or corrupted.
pub fn read_json_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => T::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_round_trip_and_corrupt_recovery() {
        let dir = std::env::temp_dir().join(format!(
            "displaycontrol-core-test-{}",
            std::process::id()
        ));
        let path = dir.join("settings.json");
        let s = Settings {
            open_lid_clamshell: true,
            debounce_ms: 500,
            ..Settings::default()
        };

        write_json_atomic(&path, &s).unwrap();
        let loaded: Settings = read_json_or_default(&path);
        assert_eq!(loaded, s);

        // Older settings.json files without profile_hotkey migrate with the default.
        let migrated: Settings = serde_json::from_str(
            r#"{"open_lid_clamshell":false,"confirm_enabled":true,"launch_at_login":true,"hide_to_tray_on_close":true,"restore_on_quit":true,"debounce_ms":350,"wake_settle_ms":1500,"restore_hotkey":"Cmd+Option+Shift+R"}"#,
        )
        .unwrap();
        assert_eq!(migrated.profile_hotkey, "Option+P");

        fs::write(&path, b"{not valid json").unwrap();
        let recovered: Settings = read_json_or_default(&path);
        assert_eq!(recovered, Settings::default());

        let _ = fs::remove_dir_all(&dir);
    }
}
