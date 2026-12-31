//! Local Steam detection, playtime tracking and shared resources for Playtime Tray.

pub mod steam;
pub mod storage;
pub mod tracking;

/// Embed the artwork so the installed app can run from any working directory.
pub mod icons {
    pub const IDLE: &str = include_str!("../assets/icons/idle.svg");
    pub const ADVANCE_WARNING: &str = include_str!("../assets/icons/advance-warning.svg");
    pub const PROGRESS_BASE: &str = include_str!("../assets/icons/progress-base.svg");
    pub const LIMIT_REACHED: &str = include_str!("../assets/icons/limit-reached.svg");
}
