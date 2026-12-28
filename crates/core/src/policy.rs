use crate::model::{DisplayInfo, DisplayTopology};
use crate::settings::Settings;
use thiserror::Error;

/// Safety & validation errors returned by the pure policy engine.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PolicyError {
    #[error("display not found: {0}")]
    DisplayNotFound(String),
    #[error("cannot disable the last active display (Never-Blind guard)")]
    CannotDisableLastActiveDisplay,
    #[error("cannot set an inactive or disconnected display as primary")]
    CannotPromoteInactiveDisplay,
}

/// Action recommended by the topology watcher after a plug/unplug/wake event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FallbackAction {
    None,
    RestoreBuiltin {
        cg_id: u32,
        reason: &'static str,
    },
    ApplyOpenLidClamshell {
        builtin_cg_id: u32,
        external_cg_id: u32,
    },
}

/// Resolves a user selector (`"builtin"`, `"external"`, numeric CGID, UUID, or name substring).
pub fn match_display<'a>(
    topology: &'a DisplayTopology,
    selector: &str,
) -> Result<&'a DisplayInfo, PolicyError> {
    let q = selector.trim().to_lowercase();
    if q.is_empty() {
        return Err(PolicyError::DisplayNotFound(selector.to_string()));
    }

    if q == "builtin" || q == "internal" || q == "laptop" {
        return topology
            .displays
            .iter()
            .find(|d| d.is_builtin && d.is_connected)
            .ok_or_else(|| PolicyError::DisplayNotFound(selector.to_string()));
    }

    if q == "external" || q == "ext" {
        return topology
            .displays
            .iter()
            .find(|d| !d.is_builtin && d.is_connected)
            .ok_or_else(|| PolicyError::DisplayNotFound(selector.to_string()));
    }

    if let Ok(cg_id) = q.parse::<u32>() {
        if let Some(found) = topology.displays.iter().find(|d| d.cg_id == cg_id) {
            return Ok(found);
        }
    }

    if let Some(found) = topology
        .displays
        .iter()
        .find(|d| d.persistent_uuid.to_lowercase() == q)
    {
        return Ok(found);
    }

    topology
        .displays
        .iter()
        .find(|d| d.name.to_lowercase().contains(&q) && d.is_connected)
        .ok_or_else(|| PolicyError::DisplayNotFound(selector.to_string()))
}

/// Enforces the Never-Blind invariant before toggling a display.
pub fn validate_set_enabled(
    topology: &DisplayTopology,
    target_cg_id: u32,
    enabled: bool,
) -> Result<(), PolicyError> {
    let target = topology
        .displays
        .iter()
        .find(|d| d.cg_id == target_cg_id && d.is_connected)
        .ok_or_else(|| PolicyError::DisplayNotFound(target_cg_id.to_string()))?;

    if !enabled && target.is_active && topology.active_count() <= 1 {
        return Err(PolicyError::CannotDisableLastActiveDisplay);
    }

    Ok(())
}

/// Evaluates whether the watcher should automatically restore the built-in screen
/// or engage Open-Lid Clamshell Mode after a topology change.
///
/// `external_just_connected` must be `true` ONLY on a `0 -> >=1` external monitor
/// connect transition so Open-Lid Clamshell never fights manual user toggles.
pub fn evaluate_fallback(
    topology: &DisplayTopology,
    settings: &Settings,
    after_wake: bool,
) -> FallbackAction {
    evaluate_fallback_edge(topology, settings, after_wake, false)
}

pub fn evaluate_fallback_edge(
    topology: &DisplayTopology,
    settings: &Settings,
    after_wake: bool,
    external_just_connected: bool,
) -> FallbackAction {
    let active_total = topology.active_count();
    let active_ext = topology.active_external_count();

    // Display/system sleep is not an unplug. While an external display is asleep,
    // never treat it as disconnected and never reconfigure WindowServer mid-sleep.
    if !after_wake {
        let external_asleep = topology
            .displays
            .iter()
            .any(|d| !d.is_builtin && d.is_connected && d.is_asleep);
        if external_asleep {
            return FallbackAction::None;
        }
    }

    if let Some(builtin) = topology.builtin() {
        if active_total == 0 {
            return FallbackAction::RestoreBuiltin {
                cg_id: builtin.cg_id,
                reason: if after_wake {
                    "wake-from-sleep guard: zero active displays"
                } else {
                    "zero active displays detected"
                },
            };
        }

        if !builtin.is_active && active_ext == 0 {
            return FallbackAction::RestoreBuiltin {
                cg_id: builtin.cg_id,
                reason: "external disconnected while built-in was disabled",
            };
        }

        if external_just_connected && settings.open_lid_clamshell && builtin.is_active && active_ext > 0 {
            if let Some(ext) = topology
                .displays
                .iter()
                .find(|d| !d.is_builtin && d.is_connected && d.is_active)
            {
                return FallbackAction::ApplyOpenLidClamshell {
                    builtin_cg_id: builtin.cg_id,
                    external_cg_id: ext.cg_id,
                };
            }
        }
    }

    FallbackAction::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ArrangeMode, DisplayBounds};

    fn sample_topology(builtin_active: bool, ext_connected: bool, ext_active: bool) -> DisplayTopology {
        let mut displays = vec![DisplayInfo {
            cg_id: 1,
            persistent_uuid: "37D8832A-2D66-02CA-B9F7-8F30A301B230".to_string(),
            vendor_id: 0x0610,
            model_id: 0xA04A,
            serial_number: 0,
            name: "Built-in Retina Display".to_string(),
            connection: "Color LCD".to_string(),
            is_builtin: true,
            is_connected: true,
            is_active: builtin_active,
            is_asleep: false,
            is_primary: builtin_active,
            bounds: DisplayBounds::new(0.0, 0.0, 1792.0, 1120.0),
            native_width: 3072,
            native_height: 1920,
            refresh_hz: 60,
            hidpi: true,
            modes: vec![],
            brightness: 82,
            brightness_supported: true,
            warmth_k: 6500,
            contrast: 100,
        }];

        if ext_connected {
            displays.push(DisplayInfo {
                cg_id: 2,
                persistent_uuid: "A41F90C1-8B12-4E04-A123-A41F90C1C214".to_string(),
                vendor_id: 0x10AC,
                model_id: 0xA036,
                serial_number: 12345,
                name: "DELL SP2309W".to_string(),
                connection: "Thunderbolt / DisplayPort".to_string(),
                is_builtin: false,
                is_connected: true,
                is_active: ext_active,
                is_asleep: false,
                is_primary: !builtin_active && ext_active,
                bounds: DisplayBounds::new(1792.0, 0.0, 2048.0, 1152.0),
                native_width: 2048,
                native_height: 1152,
                refresh_hz: 60,
                hidpi: false,
                modes: vec![],
                brightness: 74,
                brightness_supported: false,
                warmth_k: 6500,
                contrast: 100,
            });
        }

        DisplayTopology {
            displays,
            arrange_mode: ArrangeMode::Extend,
            gpu_renderer: "AMD Radeon Pro 5500M".to_string(),
        }
    }

    #[test]
    fn refuses_disabling_last_active_display() {
        let topo = sample_topology(true, false, false);
        assert_eq!(
            validate_set_enabled(&topo, 1, false),
            Err(PolicyError::CannotDisableLastActiveDisplay)
        );
    }

    #[test]
    fn allows_disabling_builtin_when_external_is_active() {
        let topo = sample_topology(true, true, true);
        assert_eq!(validate_set_enabled(&topo, 1, false), Ok(()));
    }

    #[test]
    fn restores_builtin_when_external_detaches() {
        let topo = sample_topology(false, false, false);
        let settings = Settings::default();
        assert!(matches!(
            evaluate_fallback(&topo, &settings, false),
            FallbackAction::RestoreBuiltin { cg_id: 1, .. }
        ));
    }

    #[test]
    fn engages_open_lid_clamshell_only_on_connect_edge() {
        let topo = sample_topology(true, true, true);
        let settings = Settings {
            open_lid_clamshell: true,
            ..Settings::default()
        };
        // Steady state (user manually turned built-in back ON): MUST NOT fight user!
        assert_eq!(evaluate_fallback(&topo, &settings, false), FallbackAction::None);
        // Fresh external connect edge (0 -> 1): applies Open-Lid Clamshell.
        assert_eq!(
            evaluate_fallback_edge(&topo, &settings, false, true),
            FallbackAction::ApplyOpenLidClamshell {
                builtin_cg_id: 1,
                external_cg_id: 2
            }
        );
    }

    #[test]
    fn does_not_restore_builtin_when_external_is_asleep() {
        let mut topo = sample_topology(false, true, false);
        if let Some(ext) = topo.displays.iter_mut().find(|d| !d.is_builtin) {
            ext.is_asleep = true;
        }
        let settings = Settings {
            open_lid_clamshell: true,
            ..Settings::default()
        };
        // Display sleep is not an unplug: keep builtin off and touch nothing.
        assert_eq!(evaluate_fallback(&topo, &settings, false), FallbackAction::None);
    }

    #[test]
    fn restores_builtin_after_wake_if_external_is_still_asleep() {
        let mut topo = sample_topology(false, true, false);
        if let Some(ext) = topo.displays.iter_mut().find(|d| !d.is_builtin) {
            ext.is_asleep = true;
        }
        assert!(matches!(
            evaluate_fallback(&topo, &Settings::default(), true),
            FallbackAction::RestoreBuiltin { cg_id: 1, .. }
        ));
    }

    #[test]
    fn identifies_macos_virtual_placeholder_displays() {
        let mut topo = sample_topology(true, true, true);
        assert!(!topo.displays[0].is_virtual_placeholder());
        topo.displays[0].vendor_id = DisplayInfo::VIRTUAL_VENDOR_UNKN;
        assert!(topo.displays[0].is_virtual_placeholder());
    }

    #[test]
    fn identifies_phantom_display_slots() {
        let mut topo = sample_topology(true, true, true);
        assert!(!topo.displays[0].is_phantom());
        assert!(!topo.displays[1].is_phantom());
        let mut phantom = topo.displays[1].clone();
        phantom.persistent_uuid = "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF".to_string();
        phantom.native_width = 1;
        phantom.native_height = 1;
        phantom.is_connected = false;
        phantom.is_active = false;
        assert!(phantom.is_phantom());
        topo.displays.push(phantom);
        assert_eq!(topo.active_count(), 2);
    }

    #[test]
    fn matches_by_alias_uuid_id_and_name() {
        let topo = sample_topology(true, true, true);
        assert_eq!(match_display(&topo, "builtin").unwrap().cg_id, 1);
        assert_eq!(match_display(&topo, "external").unwrap().cg_id, 2);
        assert_eq!(match_display(&topo, "2").unwrap().name, "DELL SP2309W");
        assert_eq!(match_display(&topo, "sp2309w").unwrap().cg_id, 2);
        assert_eq!(
            match_display(&topo, "37D8832A-2D66-02CA-B9F7-8F30A301B230")
                .unwrap()
                .cg_id,
            1
        );
    }
}
