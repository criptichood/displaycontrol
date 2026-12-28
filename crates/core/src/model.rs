use serde::{Deserialize, Serialize};

/// Logical bounding rectangle matching `CGDisplayBounds`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DisplayBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl DisplayBounds {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Available display resolution and scaling mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayMode {
    pub logical_width: u32,
    pub logical_height: u32,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub refresh_hz: u32,
    pub hidpi: bool,
}

impl DisplayMode {
    pub fn scale_label(&self) -> String {
        if self.hidpi {
            "2×".to_string()
        } else {
            "1×".to_string()
        }
    }
}

/// Arrangement mode across connected displays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ArrangeMode {
    #[default]
    Extend,
    Mirror,
}

/// Complete metadata for a single display (online or app-disabled).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayInfo {
    /// Runtime CoreGraphics display ID (transient across reboots/docks).
    pub cg_id: u32,
    /// Persistent UUID from `CGDisplayCreateUUIDFromDisplayID` (fallback: vendor:model:serial).
    pub persistent_uuid: String,
    pub vendor_id: u32,
    pub model_id: u32,
    pub serial_number: u32,
    pub name: String,
    pub connection: String,
    pub is_builtin: bool,
    pub is_connected: bool,
    pub is_active: bool,
    /// True when the display is powered down in display/system sleep.
    /// A sleeping connected display must not be treated as physically unplugged.
    #[serde(default)]
    pub is_asleep: bool,
    pub is_primary: bool,
    pub bounds: DisplayBounds,
    pub native_width: u32,
    pub native_height: u32,
    pub refresh_hz: u32,
    pub hidpi: bool,
    pub modes: Vec<DisplayMode>,
    pub brightness: u8,
    /// True when the display exposes a software-controllable brightness channel.
    /// External monitors with only physical buttons report false.
    #[serde(default)]
    pub brightness_supported: bool,
    pub warmth_k: u16,
    pub contrast: u8,
}

impl DisplayInfo {
    /// ASCII `"unkn"` (`0x756E6B6E`) used by macOS WindowServer for temporary virtual placeholders.
    pub const VIRTUAL_VENDOR_UNKN: u32 = 0x756E_6B6E;
    /// ASCII `"virt"` (`0x76697274`) used by macOS WindowServer for temporary virtual placeholders.
    pub const VIRTUAL_MODEL_VIRT: u32 = 0x7669_7274;

    pub fn is_virtual_placeholder(&self) -> bool {
        self.vendor_id == 0
            || self.vendor_id == Self::VIRTUAL_VENDOR_UNKN
            || self.model_id == Self::VIRTUAL_MODEL_VIRT
    }

    /// Empty slots returned by SkyLight's full display list (offline, 1×1,
    /// all-FF UUID) are not real displays and must never appear in the UI.
    pub fn is_phantom(&self) -> bool {
        if self.is_builtin {
            return false;
        }
        self.persistent_uuid
            .to_ascii_uppercase()
            .starts_with("FFFFFFFF-")
            || (self.native_width <= 1 && self.native_height <= 1)
            || (self.bounds.width <= 1.0 && self.bounds.height <= 1.0)
    }

    pub fn pixel_count(&self) -> u64 {
        u64::from(self.native_width) * u64::from(self.native_height)
    }

    pub fn fallback_key(&self) -> String {
        format!(
            "{}:{}:{}:{}",
            self.vendor_id,
            self.model_id,
            self.serial_number,
            if self.is_builtin { "int" } else { "ext" }
        )
    }
}

/// Snapshot of all displays currently known to the system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DisplayTopology {
    pub displays: Vec<DisplayInfo>,
    pub arrange_mode: ArrangeMode,
    pub gpu_renderer: String,
}

impl DisplayTopology {
    pub fn active_count(&self) -> usize {
        self.displays
            .iter()
            .filter(|d| d.is_connected && d.is_active)
            .count()
    }

    pub fn active_external_count(&self) -> usize {
        self.displays
            .iter()
            .filter(|d| !d.is_builtin && d.is_connected && d.is_active)
            .count()
    }

    pub fn active_pixel_count(&self) -> u64 {
        self.displays
            .iter()
            .filter(|d| d.is_connected && d.is_active)
            .map(DisplayInfo::pixel_count)
            .sum()
    }

    pub fn builtin(&self) -> Option<&DisplayInfo> {
        self.displays.iter().find(|d| d.is_builtin)
    }

    pub fn external(&self) -> Option<&DisplayInfo> {
        self.displays.iter().find(|d| !d.is_builtin && d.is_connected)
    }
}
