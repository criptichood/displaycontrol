use displaycontrol_core::{ArrangeMode, DisplayTopology, PolicyError};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[cfg(target_os = "macos")]
pub mod macos;
pub mod hotkey;
pub mod synthetic;

pub use hotkey::{parse_hotkey, validate_hotkey, ParsedHotkey};

pub use synthetic::SyntheticDisplayBackend;

#[derive(Debug, Error)]
pub enum DisplayError {
    #[error(transparent)]
    Policy(#[from] PolicyError),
    #[error("CoreGraphics error (code {0}) during {1}")]
    CoreGraphics(i32, &'static str),
    #[error("backend error: {0}")]
    Backend(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigScope {
    /// Reverts automatically when the calling process exits/crashes.
    AppOnly,
    /// Lasts until logout.
    Session,
}

/// Platform-agnostic interface for reading and mutating OS display topology.
pub trait DisplayBackend: Send + Sync {
    fn topology(&self) -> Result<DisplayTopology, DisplayError>;
    fn set_display_enabled(&self, cg_id: u32, enabled: bool) -> Result<(), DisplayError>;
    fn set_display_enabled_scoped(
        &self,
        cg_id: u32,
        enabled: bool,
        scope: ConfigScope,
    ) -> Result<(), DisplayError> {
        let _ = scope;
        self.set_display_enabled(cg_id, enabled)
    }
    /// Applies multiple enable/disable changes plus an optional primary change.
    /// macOS overrides this so the whole transition is one CoreGraphics transaction.
    fn apply_display_changes(
        &self,
        changes: &[(u32, bool)],
        primary_id: Option<u32>,
    ) -> Result<(), DisplayError> {
        for &(cg_id, enabled) in changes.iter().filter(|(_, enabled)| *enabled) {
            self.set_display_enabled(cg_id, enabled)?;
        }
        if let Some(primary_id) = primary_id {
            self.set_primary(primary_id)?;
        }
        for &(cg_id, enabled) in changes.iter().filter(|(_, enabled)| !*enabled) {
            self.set_display_enabled(cg_id, enabled)?;
        }
        Ok(())
    }
    fn set_primary(&self, cg_id: u32) -> Result<(), DisplayError>;
    fn set_arrange_mode(&self, mode: ArrangeMode) -> Result<(), DisplayError>;
    fn set_brightness(&self, cg_id: u32, brightness: u8) -> Result<(), DisplayError> {
        let _ = (cg_id, brightness);
        Err(DisplayError::Backend(
            "software brightness is not supported on this display".to_string(),
        ))
    }
    fn set_tone(&self, cg_id: u32, warmth_k: u16, contrast: u8) -> Result<(), DisplayError> {
        let _ = (cg_id, warmth_k, contrast);
        Err(DisplayError::Backend(
            "software tone control is not supported on this display".to_string(),
        ))
    }
    fn restore_all(&self) -> Result<(), DisplayError>;
    fn reset_tone_overrides(&self) -> Result<(), DisplayError>;
    fn has_virtual_placeholder(&self) -> bool {
        false
    }
    fn has_offline_external(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FreshSnapshot {
    pub has_virtual_placeholder: bool,
    #[serde(default)]
    pub offline_external_present: bool,
    pub topology: DisplayTopology,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RescueResult {
    pub ok: bool,
    pub display_id: u32,
    pub stage: String,
    pub error: Option<String>,
}

/// Runs the built-in display rescue in the current process.
pub fn rescue_builtin(remembered_id: Option<u32>) -> RescueResult {
    #[cfg(target_os = "macos")]
    {
        macos::rescue_builtin_fresh(remembered_id)
    }
    #[cfg(not(target_os = "macos"))]
    {
        RescueResult {
            ok: false,
            display_id: remembered_id.unwrap_or(0),
            stage: "unsupported".to_string(),
            error: Some("built-in rescue is only supported on macOS".to_string()),
        }
    }
}

/// Runs the rescue in a fresh short-lived process (`displayctl __rescue`),
/// falling back to the current process if the helper cannot be started.
pub fn fresh_rescue(remembered_id: Option<u32>) -> RescueResult {
    if let Some(result) = spawn_rescue_helper(remembered_id) {
        return result;
    }
    rescue_builtin(remembered_id)
}

fn spawn_rescue_helper(remembered_id: Option<u32>) -> Option<RescueResult> {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let exe = std::env::current_exe().ok()?;
    let helper_name = if cfg!(windows) { "displayctl.exe" } else { "displayctl" };
    let sibling = exe.parent()?.join(helper_name);
    if !sibling.is_file() {
        return None;
    }
    let mut command = Command::new(sibling);
    command.arg("__rescue");
    if let Some(id) = remembered_id {
        command.args(["--builtin-id", &id.to_string()]);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Some(RescueResult {
                        ok: false,
                        display_id: remembered_id.unwrap_or(0),
                        stage: "helper timeout".to_string(),
                        error: Some("rescue helper timed out after 10s".to_string()),
                    });
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Some(RescueResult {
                    ok: false,
                    display_id: remembered_id.unwrap_or(0),
                    stage: "helper error".to_string(),
                    error: Some(e.to_string()),
                });
            }
        }
    }

    let output = child.wait_with_output().ok()?;
    let parsed = serde_json::from_slice::<RescueResult>(&output.stdout).ok();
    parsed
}

/// Direct in-process snapshot (used by the snapshot helper CLI).
pub fn snapshot_payload() -> Result<FreshSnapshot, DisplayError> {
    let backend = default_backend();
    Ok(FreshSnapshot {
        has_virtual_placeholder: backend.has_virtual_placeholder(),
        offline_external_present: backend.has_offline_external(),
        topology: backend.topology()?,
    })
}

pub fn hint_anchor_display_id(id: u32) {
    #[cfg(target_os = "macos")]
    {
        macos::hint_anchor_display_id(id);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = id;
    }
}

pub fn current_anchor_display_id() -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        macos::current_anchor_display_id()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Reads display state in a fresh short-lived process so a long-lived app
/// process whose WindowServer display list has gone stale still sees reality.
pub fn fresh_snapshot() -> FreshSnapshot {
    if let Some(snapshot) = spawn_snapshot_helper() {
        return snapshot;
    }
    snapshot_payload().unwrap_or_else(|_| FreshSnapshot {
        has_virtual_placeholder: false,
        offline_external_present: false,
        topology: DisplayTopology::default(),
    })
}

fn spawn_snapshot_helper() -> Option<FreshSnapshot> {
    use std::process::Command;
    let exe = std::env::current_exe().ok()?;
    let helper_name = if cfg!(windows) { "displayctl.exe" } else { "displayctl" };
    let sibling = exe.parent()?.join(helper_name);
    let (program, arg) = if sibling.is_file() {
        (sibling, "__snapshot")
    } else {
        (exe, "--snapshot-json")
    };
    let mut command = Command::new(program);
    command.arg(arg);
    if let Some(anchor_id) = current_anchor_display_id() {
        command.args(["--anchor-id", &anchor_id.to_string()]);
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice::<FreshSnapshot>(&output.stdout).ok()
}


/// Actions triggered by application-wide macOS hotkeys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalHotkeyAction {
    CycleProfile,
    RestoreAll,
}

/// Registers the provided hotkeys with the OS and replaces any previously
/// registered set. Must be called on the main thread on macOS.
pub fn sync_global_hotkeys(
    entries: &[(GlobalHotkeyAction, String)],
    callback: std::sync::Arc<dyn Fn(GlobalHotkeyAction) + Send + Sync>,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::sync_global_hotkeys(entries, callback)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (entries, callback);
        Err("global hotkeys are only supported on macOS".to_string())
    }
}

/// Returns the native macOS CoreGraphics backend on macOS, or the synthetic backend elsewhere.
pub fn default_backend() -> Box<dyn DisplayBackend> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacosDisplayBackend::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Box::new(SyntheticDisplayBackend::new_dual())
    }
}
