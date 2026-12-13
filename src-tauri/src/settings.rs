//! User settings, persisted as a small JSON file in the app data directory.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::endpoints;
use crate::error::Result;
use crate::util::{clamp_interval_ms, read_json_file, write_json_file};

/// Poll interval while in the menu (only a state probe runs).
pub const DEFAULT_MENU_POLL_MS: u64 = 10_000;
/// Poll interval during agent select.
pub const DEFAULT_AGENT_SELECT_POLL_MS: u64 = 3_000;
/// Poll interval during a live match (state only; stats already fetched).
pub const DEFAULT_MATCH_POLL_MS: u64 = 10_000;

/// Screen corners the overlay can dock to.
pub const OVERLAY_CORNERS: &[&str] = &["top-right", "top-left", "bottom-right", "bottom-left"];
/// Where the overlay sits unless the user moves it.
pub const DEFAULT_OVERLAY_CORNER: &str = "top-right";

/// Everything the settings screen can change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Region id from [`crate::endpoints::REGIONS`].
    pub region: String,
    /// Show the overlay automatically during agent select and matches.
    pub overlay_enabled: bool,
    /// Let mouse clicks pass through the overlay window.
    pub overlay_click_through: bool,
    /// Fetch K/D/A and HS% for lobby players (the request-heavy part).
    pub deep_stats: bool,
    /// Screen corner the overlay docks to (`top-right`, `top-left`, ...).
    pub overlay_corner: String,
    /// State poll interval in the menu.
    pub poll_menu_ms: u64,
    /// State poll interval during agent select.
    pub poll_agent_select_ms: u64,
    /// State poll interval during a live match.
    pub poll_match_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            region: endpoints::DEFAULT_REGION.to_string(),
            overlay_enabled: true,
            overlay_click_through: true,
            deep_stats: true,
            overlay_corner: DEFAULT_OVERLAY_CORNER.to_string(),
            poll_menu_ms: DEFAULT_MENU_POLL_MS,
            poll_agent_select_ms: DEFAULT_AGENT_SELECT_POLL_MS,
            poll_match_ms: DEFAULT_MATCH_POLL_MS,
        }
    }
}

impl Settings {
    /// Clamps values into the supported range and repairs unknown regions.
    pub fn sanitized(mut self) -> Self {
        if !endpoints::is_known_region(&self.region) {
            self.region = endpoints::DEFAULT_REGION.to_string();
        }
        self.region.make_ascii_lowercase();
        if !OVERLAY_CORNERS.contains(&self.overlay_corner.as_str()) {
            self.overlay_corner = DEFAULT_OVERLAY_CORNER.to_string();
        }
        self.poll_menu_ms = clamp_interval_ms(self.poll_menu_ms);
        self.poll_agent_select_ms = clamp_interval_ms(self.poll_agent_select_ms);
        self.poll_match_ms = clamp_interval_ms(self.poll_match_ms);
        self
    }

    /// True when `other` would need a new login/roster cycle (region change).
    pub fn region_changed(&self, other: &Self) -> bool {
        !self.region.eq_ignore_ascii_case(&other.region)
    }
}

/// Loads settings, returning defaults when the file is missing or invalid.
pub fn load(path: &Path) -> Settings {
    read_json_file::<Settings>(path)
        .map(Settings::sanitized)
        .unwrap_or_default()
}

/// Persists settings atomically.
pub fn save(path: &Path, settings: &Settings) -> Result<()> {
    write_json_file(path, settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_documented_budget() {
        let settings = Settings::default();
        assert_eq!(settings.region, "eu");
        assert_eq!(settings.poll_menu_ms, 10_000);
        assert_eq!(settings.poll_agent_select_ms, 3_000);
        assert_eq!(settings.poll_match_ms, 10_000);
        assert!(settings.overlay_enabled);
        assert!(settings.overlay_click_through);
        assert_eq!(settings.overlay_corner, "top-right");
    }

    #[test]
    fn round_trip_through_a_file() {
        let dir = std::env::temp_dir().join(format!("valoradar-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let settings = Settings {
            region: "na".to_string(),
            overlay_enabled: false,
            ..Settings::default()
        };
        save(&path, &settings).unwrap();
        assert_eq!(load(&path), settings.sanitized());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_or_corrupt_file_yields_defaults() {
        let dir =
            std::env::temp_dir().join(format!("valoradar-settings-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        assert_eq!(load(&path), Settings::default());
        std::fs::write(&path, b"nope").unwrap();
        assert_eq!(load(&path), Settings::default());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sanitize_repairs_region_and_intervals() {
        let settings = Settings {
            region: "MARS".to_string(),
            poll_menu_ms: 5,
            poll_agent_select_ms: 999_999,
            poll_match_ms: 4_000,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(settings.region, "eu");
        assert_eq!(settings.poll_menu_ms, 2_000);
        assert_eq!(settings.poll_agent_select_ms, 60_000);
        assert_eq!(settings.poll_match_ms, 4_000);
        assert_eq!(settings.overlay_corner, "top-right", "repaired bad corner");
    }

    #[test]
    fn overlay_corner_only_accepts_known_values() {
        for corner in OVERLAY_CORNERS {
            let settings = Settings {
                overlay_corner: (*corner).to_string(),
                ..Settings::default()
            }
            .sanitized();
            assert_eq!(settings.overlay_corner, *corner);
        }
    }

    #[test]
    fn region_change_detection_is_case_insensitive() {
        let base = Settings::default();
        let mut other = base.clone();
        assert!(!base.region_changed(&other));
        other.region = "EU".to_string();
        assert!(!base.region_changed(&other));
        other.region = "na".to_string();
        assert!(base.region_changed(&other));
    }
}
