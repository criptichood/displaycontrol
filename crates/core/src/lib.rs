pub mod event_log;
pub mod model;
pub mod policy;
pub mod profiles;
pub mod settings;

pub use event_log::{EventCategory, EventEntry, EventLog};
pub use model::{
    ArrangeMode, DisplayBounds, DisplayInfo, DisplayMode, DisplayTopology,
};
pub use policy::{
    evaluate_fallback, evaluate_fallback_edge, match_display, validate_set_enabled, FallbackAction,
    PolicyError,
};
pub use profiles::{default_profiles, DisplayProfile, ProfileTrigger};
pub use settings::{default_data_dir, read_json_or_default, write_json_atomic, AppState, Settings};
