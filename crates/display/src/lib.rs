use displaycontrol_core::{ArrangeMode, DisplayTopology, PolicyError};
use thiserror::Error;

#[cfg(target_os = "macos")]
pub mod macos;
pub mod synthetic;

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

/// Platform-agnostic interface for reading and mutating OS display topology.
pub trait DisplayBackend: Send + Sync {
    fn topology(&self) -> Result<DisplayTopology, DisplayError>;
    fn set_display_enabled(&self, cg_id: u32, enabled: bool) -> Result<(), DisplayError>;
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
