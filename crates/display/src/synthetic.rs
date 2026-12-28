use crate::{DisplayBackend, DisplayError};
use displaycontrol_core::{
    evaluate_fallback, evaluate_fallback_edge, validate_set_enabled, ArrangeMode, DisplayBounds,
    DisplayInfo, DisplayMode, DisplayTopology, FallbackAction, PolicyError, Settings,
};
use std::sync::Mutex;

/// Deterministic in-memory multi-display backend for CI, unit tests, and non-macOS builds.
pub struct SyntheticDisplayBackend {
    inner: Mutex<DisplayTopology>,
}

impl SyntheticDisplayBackend {
    pub fn new_dual() -> Self {
        let displays = vec![
            DisplayInfo {
                cg_id: 1,
                persistent_uuid: "37D8832A-2D66-02CA-B9F7-8F30A301B230".to_string(),
                vendor_id: 0x0610,
                model_id: 0xA04A,
                serial_number: 0,
                name: "Built-in Retina Display".to_string(),
                connection: "Color LCD".to_string(),
                is_builtin: true,
                is_connected: true,
                is_active: true,
                is_primary: true,
                bounds: DisplayBounds::new(0.0, 0.0, 1792.0, 1120.0),
                native_width: 3072,
                native_height: 1920,
                refresh_hz: 60,
                hidpi: true,
                modes: vec![
                    DisplayMode {
                        logical_width: 1536,
                        logical_height: 960,
                        pixel_width: 3072,
                        pixel_height: 1920,
                        refresh_hz: 60,
                        hidpi: true,
                    },
                    DisplayMode {
                        logical_width: 1792,
                        logical_height: 1120,
                        pixel_width: 3072,
                        pixel_height: 1920,
                        refresh_hz: 60,
                        hidpi: true,
                    },
                ],
                brightness: 82,
                warmth_k: 6500,
                contrast: 100,
            },
            DisplayInfo {
                cg_id: 2,
                persistent_uuid: "A41F90C1-8B12-4E04-A123-A41F90C1C214".to_string(),
                vendor_id: 0x10AC,
                model_id: 0xA036,
                serial_number: 12345,
                name: "DELL SP2309W".to_string(),
                connection: "Thunderbolt / DisplayPort".to_string(),
                is_builtin: false,
                is_connected: true,
                is_active: true,
                is_primary: false,
                bounds: DisplayBounds::new(1792.0, 0.0, 2048.0, 1152.0),
                native_width: 2048,
                native_height: 1152,
                refresh_hz: 60,
                hidpi: false,
                modes: vec![DisplayMode {
                    logical_width: 2048,
                    logical_height: 1152,
                    pixel_width: 2048,
                    pixel_height: 1152,
                    refresh_hz: 60,
                    hidpi: false,
                }],
                brightness: 74,
                warmth_k: 6500,
                contrast: 100,
            },
        ];

        Self {
            inner: Mutex::new(DisplayTopology {
                displays,
                arrange_mode: ArrangeMode::Extend,
                gpu_renderer: "AMD Radeon Pro 5500M".to_string(),
            }),
        }
    }

    /// Simulates physically unplugging the external display and applying the policy engine.
    pub fn unplug_external_and_recover(&self, settings: &Settings) -> FallbackAction {
        let mut topo = self.inner.lock().expect("synthetic lock");
        if let Some(ext) = topo.displays.iter_mut().find(|d| !d.is_builtin) {
            ext.is_connected = false;
            ext.is_active = false;
            ext.is_primary = false;
        }
        let action = evaluate_fallback(&topo, settings, false);
        if let FallbackAction::RestoreBuiltin { cg_id, .. } = action {
            if let Some(builtin) = topo.displays.iter_mut().find(|d| d.cg_id == cg_id) {
                builtin.is_active = true;
                builtin.is_primary = true;
                builtin.bounds.x = 0.0;
                builtin.bounds.y = 0.0;
            }
        }
        ensure_primary(&mut topo);
        action
    }

    /// Simulates plugging the external monitor back in and applying Open-Lid Clamshell if enabled.
    pub fn reconnect_external_and_apply(&self, settings: &Settings) -> FallbackAction {
        let mut topo = self.inner.lock().expect("synthetic lock");
        if let Some(ext) = topo.displays.iter_mut().find(|d| !d.is_builtin) {
            ext.is_connected = true;
            ext.is_active = true;
        }
        let action = evaluate_fallback_edge(&topo, settings, false, true);
        if let FallbackAction::ApplyOpenLidClamshell {
            builtin_cg_id,
            external_cg_id,
        } = action
        {
            for d in &mut topo.displays {
                d.is_active = d.cg_id != builtin_cg_id && d.is_connected;
                d.is_primary = d.cg_id == external_cg_id;
            }
        }
        ensure_primary(&mut topo);
        action
    }
}

fn ensure_primary(topo: &mut DisplayTopology) {
    if topo
        .displays
        .iter()
        .any(|d| d.is_connected && d.is_active && d.is_primary)
    {
        return;
    }
    if let Some(first_active) = topo
        .displays
        .iter_mut()
        .find(|d| d.is_connected && d.is_active)
    {
        first_active.is_primary = true;
    }
}

impl DisplayBackend for SyntheticDisplayBackend {
    fn topology(&self) -> Result<DisplayTopology, DisplayError> {
        Ok(self.inner.lock().expect("synthetic lock").clone())
    }

    fn set_display_enabled(&self, cg_id: u32, enabled: bool) -> Result<(), DisplayError> {
        let mut topo = self.inner.lock().expect("synthetic lock");
        validate_set_enabled(&topo, cg_id, enabled)?;
        let target = topo
            .displays
            .iter_mut()
            .find(|d| d.cg_id == cg_id && d.is_connected)
            .ok_or_else(|| PolicyError::DisplayNotFound(cg_id.to_string()))?;
        target.is_active = enabled;
        if !enabled {
            target.is_primary = false;
        }
        ensure_primary(&mut topo);
        Ok(())
    }

    fn set_primary(&self, cg_id: u32) -> Result<(), DisplayError> {
        let mut topo = self.inner.lock().expect("synthetic lock");
        let is_eligible = topo
            .displays
            .iter()
            .any(|d| d.cg_id == cg_id && d.is_connected && d.is_active);
        if !is_eligible {
            return Err(PolicyError::CannotPromoteInactiveDisplay.into());
        }
        for d in &mut topo.displays {
            d.is_primary = d.cg_id == cg_id;
        }
        Ok(())
    }

    fn set_arrange_mode(&self, mode: ArrangeMode) -> Result<(), DisplayError> {
        let mut topo = self.inner.lock().expect("synthetic lock");
        topo.arrange_mode = mode;
        Ok(())
    }

    fn restore_all(&self) -> Result<(), DisplayError> {
        let mut topo = self.inner.lock().expect("synthetic lock");
        for d in &mut topo.displays {
            if d.is_connected {
                d.is_active = true;
                d.warmth_k = 6500;
                d.contrast = 100;
            }
        }
        ensure_primary(&mut topo);
        Ok(())
    }

    fn reset_tone_overrides(&self) -> Result<(), DisplayError> {
        let mut topo = self.inner.lock().expect("synthetic lock");
        for d in &mut topo.displays {
            d.warmth_k = 6500;
            d.contrast = 100;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unplug_auto_restores_builtin_when_disconnected() {
        let backend = SyntheticDisplayBackend::new_dual();
        let settings = Settings::default();

        backend.set_display_enabled(1, false).unwrap();
        let topo = backend.topology().unwrap();
        assert!(!topo.builtin().unwrap().is_active);
        assert!(topo.external().unwrap().is_primary);

        let action = backend.unplug_external_and_recover(&settings);
        assert!(matches!(
            action,
            FallbackAction::RestoreBuiltin { cg_id: 1, .. }
        ));
        let recovered = backend.topology().unwrap();
        assert!(recovered.builtin().unwrap().is_active);
        assert!(recovered.builtin().unwrap().is_primary);
    }

    #[test]
    fn never_blind_guard_rejects_last_active_in_backend() {
        let backend = SyntheticDisplayBackend::new_dual();
        backend.set_display_enabled(1, false).unwrap();
        let err = backend.set_display_enabled(2, false).unwrap_err();
        assert!(matches!(
            err,
            DisplayError::Policy(PolicyError::CannotDisableLastActiveDisplay)
        ));
    }

    #[test]
    fn reconnect_applies_open_lid_clamshell_when_enabled() {
        let backend = SyntheticDisplayBackend::new_dual();
        let settings = Settings {
            open_lid_clamshell: true,
            ..Settings::default()
        };

        backend.unplug_external_and_recover(&settings);
        let action = backend.reconnect_external_and_apply(&settings);
        assert!(matches!(
            action,
            FallbackAction::ApplyOpenLidClamshell { .. }
        ));
        let topo = backend.topology().unwrap();
        assert!(!topo.builtin().unwrap().is_active);
        assert!(topo.external().unwrap().is_active);
        assert!(topo.external().unwrap().is_primary);
    }
}
