use crate::model::ArrangeMode;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileTrigger {
    Manual,
    ExternalConnected,
    ExternalDisconnected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayProfile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub trigger: ProfileTrigger,
    pub builtin_active: bool,
    pub external_active: bool,
    pub prefer_external_primary: bool,
    pub arrange_mode: ArrangeMode,
}

pub fn default_profiles() -> Vec<DisplayProfile> {
    vec![
        DisplayProfile {
            id: "desk-single".to_string(),
            name: "Desk Single".to_string(),
            description:
                "Disconnect built-in Retina while lid stays open; route everything to external."
                    .to_string(),
            trigger: ProfileTrigger::ExternalConnected,
            builtin_active: false,
            external_active: true,
            prefer_external_primary: true,
            arrange_mode: ArrangeMode::Extend,
        },
        DisplayProfile {
            id: "dual-studio".to_string(),
            name: "Dual Studio".to_string(),
            description:
                "Both displays active in Extended mode with Built-in Retina as primary workspace."
                    .to_string(),
            trigger: ProfileTrigger::Manual,
            builtin_active: true,
            external_active: true,
            prefer_external_primary: false,
            arrange_mode: ArrangeMode::Extend,
        },
        DisplayProfile {
            id: "portable".to_string(),
            name: "Portable Built-in".to_string(),
            description: "Built-in Retina panel only at optimal HiDPI scaling for battery life."
                .to_string(),
            trigger: ProfileTrigger::ExternalDisconnected,
            builtin_active: true,
            external_active: false,
            prefer_external_primary: false,
            arrange_mode: ArrangeMode::Extend,
        },
        DisplayProfile {
            id: "mirror-present".to_string(),
            name: "Mirror Presentation".to_string(),
            description: "Mirror desktop across both displays for presenting.".to_string(),
            trigger: ProfileTrigger::Manual,
            builtin_active: true,
            external_active: true,
            prefer_external_primary: false,
            arrange_mode: ArrangeMode::Mirror,
        },
    ]
}

/// Returns the profile whose power state matches the live display topology.
pub fn infer_profile_id(
    profiles: &[DisplayProfile],
    builtin_active: bool,
    external_active: bool,
) -> Option<String> {
    profiles
        .iter()
        .find(|p| p.builtin_active == builtin_active && p.external_active == external_active)
        .map(|p| p.id.clone())
}

/// Picks the next applicable profile for hotkey/one-click cycling.
///
/// Profiles that require an external display are skipped when none is connected.
/// When no display is active (for example after a failed wake), profiles that
/// restore the built-in display are preferred so a visible screen comes back first.
pub fn next_applicable_profile(
    profiles: &[DisplayProfile],
    active_profile_id: Option<&str>,
    builtin_active: bool,
    external_active: bool,
    has_external: bool,
    no_active_displays: bool,
) -> Option<DisplayProfile> {
    let is_applicable = |profile: &DisplayProfile| !profile.external_active || has_external;

    if no_active_displays {
        return profiles
            .iter()
            .find(|p| p.builtin_active && is_applicable(p))
            .or_else(|| profiles.iter().find(|p| is_applicable(p)))
            .cloned();
    }

    let start = active_profile_id
        .and_then(|id| profiles.iter().position(|p| p.id == id))
        .or_else(|| {
            profiles.iter().position(|p| {
                p.builtin_active == builtin_active && p.external_active == external_active
            })
        })?;

    for step in 1..=profiles.len() {
        let candidate = &profiles[(start + step) % profiles.len()];
        if is_applicable(candidate) {
            return Some(candidate.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_to_next_applicable_profile() {
        let profiles = default_profiles();
        let next = next_applicable_profile(
            &profiles,
            Some("desk-single"),
            false,
            true,
            true,
            false,
        )
        .unwrap();
        assert_eq!(next.id, "dual-studio");
    }

    #[test]
    fn skips_profiles_that_need_a_missing_external_display() {
        let profiles = default_profiles();
        let next = next_applicable_profile(
            &profiles,
            Some("portable"),
            true,
            false,
            false,
            false,
        )
        .unwrap();
        assert_eq!(next.id, "portable");
    }

    #[test]
    fn prefers_builtin_restoring_profile_when_no_display_is_active() {
        let profiles = default_profiles();
        let next = next_applicable_profile(
            &profiles,
            Some("desk-single"),
            false,
            false,
            true,
            true,
        )
        .unwrap();
        assert_eq!(next.id, "dual-studio");
        let next = next_applicable_profile(
            &profiles,
            Some("desk-single"),
            false,
            false,
            false,
            true,
        )
        .unwrap();
        assert_eq!(next.id, "portable");
    }
}
