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
    fn set_primary(&self, cg_id: u32) -> Result<(), DisplayError>;
    fn set_arrange_mode(&self, mode: ArrangeMode) -> Result<(), DisplayError>;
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
