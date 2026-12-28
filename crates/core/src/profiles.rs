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
