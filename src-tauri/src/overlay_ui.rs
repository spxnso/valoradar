//! Overlay geometry: panel size, docking and the kill-feed guard.
//!
//! Every number here mirrors `design-tokens.css` at the repository root, and the
//! `design_tokens_match` test parses that file and fails when the two drift
//! apart. The values themselves come from measuring VALORANT's own HUD:
//!
//! * a kill-feed entry is ~350x34 physical px at 1920x1080 and the feed starts
//!   at y≈78, so five entries plus the round bar occupy the top ~336 px;
//! * the panel is docked under that reserve, never on top of it;
//! * the panel is capped at 40 % of the screen height and condenses its rows
//!   instead of growing.

/// Panel width in CSS px. Content condenses rather than the panel widening.
pub const PANEL_WIDTH: f64 = 320.0;
/// Inner padding of the panel.
pub const PANEL_PAD: f64 = 10.0;
/// The single 45° chamfer on the top-left corner.
pub const CORNER_CUT: f64 = 10.0;
/// One scoreboard row.
pub const ROW_HEIGHT: f64 = 30.0;
/// Panel title bar.
pub const HEADER_HEIGHT: f64 = 28.0;
/// Column-label strip.
pub const LABELS_HEIGHT: f64 = 16.0;
/// `ALLIES` / `ENEMIES` section labels, one per team.
pub const TEAM_TITLE_HEIGHT: f64 = 20.0;
/// Slate separator between the ally and enemy blocks.
pub const SEPARATOR_HEIGHT: f64 = 8.0;
/// Rows per team: a Valorant lobby always has five per side.
pub const ROWS_PER_TEAM: f64 = 5.0;
/// Hard cap on the rows a free-for-all lobby can show (deathmatch seats 12).
pub const MAX_FREE_FOR_ALL_ROWS: usize = 12;
/// Row height used for a free-for-all list, 2 px tighter than a team row so a
/// full twelve-player deathmatch still fits inside the height budget.
pub const FFA_ROW_HEIGHT: f64 = 28.0;
/// Margin from the screen edge when the user has not moved the panel.
pub const SCREEN_EDGE: f64 = 16.0;
/// Width of the game's kill-feed zone, measured at a 1080p client.
pub const KILLFEED_WIDTH_1080: f64 = 480.0;
/// Height of the game's kill-feed zone, measured at a 1080p client.
pub const KILLFEED_RESERVE_1080: f64 = 336.0;
/// Gap between the kill feed and the top of the panel.
pub const KILLFEED_GAP: f64 = 12.0;
/// Hard cap on the panel height, as a fraction of the screen height.
pub const MAX_HEIGHT_RATIO: f64 = 0.4;
/// Show/hide fade; the only animation the overlay is allowed to have.
pub const FADE_MS: u64 = 150;
/// Default top margin: parked just below the kill-feed reserve at 1080p.
pub const DEFAULT_TOP: u32 = 348;
/// Default right margin.
pub const DEFAULT_RIGHT: u32 = SCREEN_EDGE as u32;

/// Reference screen height the kill-feed reserve was measured at.
const REFERENCE_HEIGHT: f64 = 1080.0;

/// Where the overlay window goes, in CSS (logical) pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Window width.
    pub width: f64,
    /// Window height.
    pub height: f64,
}

/// Height the panel wants before any clamping, for a two-team lobby.
pub fn natural_height() -> f64 {
    natural_height_for(true, (ROWS_PER_TEAM * 2.0) as usize)
}

/// Height the panel wants for a roster.
///
/// Team modes always reserve five rows per side so arriving data fills cells in
/// place. Free-for-all modes (deathmatch, arena) show one list, so they get one
/// section title and one row per player, at [`FFA_ROW_HEIGHT`].
pub fn natural_height_for(team_based: bool, players: usize) -> f64 {
    let chrome = PANEL_PAD * 2.0 + HEADER_HEIGHT + LABELS_HEIGHT;
    if team_based {
        return chrome
            + TEAM_TITLE_HEIGHT * 2.0
            + ROWS_PER_TEAM * 2.0 * ROW_HEIGHT
            + SEPARATOR_HEIGHT;
    }
    let rows = players.clamp(1, MAX_FREE_FOR_ALL_ROWS) as f64;
    chrome + TEAM_TITLE_HEIGHT + rows * FFA_ROW_HEIGHT
}

/// Height of the game's kill-feed zone on a screen this tall.
pub fn killfeed_reserve(screen_height: f64) -> f64 {
    (KILLFEED_RESERVE_1080 * screen_height / REFERENCE_HEIGHT).round()
}

/// The rectangle the game keeps for its kill feed, in screen CSS px:
/// `(x, y, width, height)`, anchored to the top-right corner.
pub fn killfeed_zone(screen_width: f64, screen_height: f64) -> (f64, f64, f64, f64) {
    let scale = screen_height / REFERENCE_HEIGHT;
    let width = KILLFEED_WIDTH_1080 * scale;
    (
        screen_width - width,
        0.0,
        width,
        killfeed_reserve(screen_height),
    )
}

/// Docks the panel to the top-right corner, under the kill feed.
///
/// `top_margin` and `right_margin` are the user's settings (CSS px). The result
/// is clamped so the panel never enters the kill-feed zone, never runs off the
/// screen and never exceeds [`MAX_HEIGHT_RATIO`] of the screen height.
pub fn place(
    screen_width: f64,
    screen_height: f64,
    top_margin: u32,
    right_margin: u32,
) -> Placement {
    place_for(
        screen_width,
        screen_height,
        top_margin,
        right_margin,
        true,
        (ROWS_PER_TEAM * 2.0) as usize,
    )
}

/// [`place`] for a specific roster shape.
pub fn place_for(
    screen_width: f64,
    screen_height: f64,
    top_margin: u32,
    right_margin: u32,
    team_based: bool,
    players: usize,
) -> Placement {
    let width = PANEL_WIDTH.min(screen_width - SCREEN_EDGE * 2.0).max(160.0);
    let height =
        natural_height_for(team_based, players).min((screen_height * MAX_HEIGHT_RATIO).floor());
    let floor_top = killfeed_reserve(screen_height) + KILLFEED_GAP;
    let ceiling_top = (screen_height - SCREEN_EDGE - height).max(floor_top);
    let y = f64::from(top_margin).clamp(floor_top, ceiling_top);
    let x = (screen_width - f64::from(right_margin) - width)
        .clamp(0.0, (screen_width - width).max(0.0));
    Placement {
        x,
        y,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal parser for `design-tokens.css`: returns `name -> first value`.
    fn token(name: &str) -> String {
        let css = include_str!("../../design-tokens.css");
        let key = format!("--vr-{name}:");
        let line = css
            .lines()
            .map(str::trim)
            .find(|line| line.starts_with(&key))
            .unwrap_or_else(|| panic!("token --vr-{name} missing from design-tokens.css"));
        line[key.len()..]
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    fn token_px(name: &str) -> f64 {
        token(name)
            .trim_end_matches("px")
            .parse()
            .unwrap_or_else(|_| panic!("--vr-{name} is not a pixel value"))
    }

    #[test]
    fn design_tokens_match() {
        assert_eq!(token_px("panel-width"), PANEL_WIDTH);
        assert_eq!(token_px("panel-pad"), PANEL_PAD);
        assert_eq!(token_px("corner-cut"), CORNER_CUT);
        assert_eq!(token_px("row-height"), ROW_HEIGHT);
        assert_eq!(token_px("row-height-ffa"), FFA_ROW_HEIGHT);
        assert_eq!(token_px("header-height"), HEADER_HEIGHT);
        assert_eq!(token_px("labels-height"), LABELS_HEIGHT);
        assert_eq!(token_px("team-title-height"), TEAM_TITLE_HEIGHT);
        assert_eq!(token_px("separator-height"), SEPARATOR_HEIGHT);
        assert_eq!(token_px("screen-edge"), SCREEN_EDGE);
        assert_eq!(token_px("killfeed-reserve"), KILLFEED_RESERVE_1080);
        assert_eq!(token_px("killfeed-gap"), KILLFEED_GAP);
        assert_eq!(
            token("panel-max-height-ratio"),
            MAX_HEIGHT_RATIO.to_string()
        );
        assert_eq!(token("fade-ms"), format!("{FADE_MS}ms"));
    }

    #[test]
    fn brand_palette_is_not_negotiable() {
        assert_eq!(token("red"), "#ff4655");
        assert_eq!(token("navy"), "#0f1923");
        assert_eq!(token("white"), "#ece8e1");
        assert_eq!(token("slate"), "#5a6672");
    }

    #[test]
    fn natural_height_holds_ten_rows() {
        // 2*10 padding + 28 header + 16 labels + 2*20 team titles + 300 rows + 8 separator
        assert_eq!(natural_height(), 412.0);
    }

    #[test]
    fn a_full_deathmatch_still_fits_the_height_budget() {
        let twelve = natural_height_for(false, 12);
        // 20 padding + 28 header + 16 labels + 20 section + 12*28 rows
        assert_eq!(twelve, 420.0);
        // 40 % of 1080 is 432, so a full lobby never clips or grows past it.
        assert!(twelve <= 1080.0 * MAX_HEIGHT_RATIO);
        assert!(natural_height_for(false, 8) < twelve);
        // An absurd roster is capped instead of running off the screen.
        assert_eq!(natural_height_for(false, 64), twelve);
    }

    #[test]
    fn the_free_for_all_panel_never_touches_the_kill_feed() {
        for height in [720.0, 1080.0, 1440.0] {
            let p = place_for(1920.0, height, 0, 16, false, 12);
            assert!(p.y >= killfeed_reserve(height));
            assert!(p.y + p.height <= height);
        }
    }

    #[test]
    fn default_dock_clears_the_kill_feed_at_1080p() {
        let screen = (1920.0, 1080.0);
        let placement = place(screen.0, screen.1, DEFAULT_TOP, DEFAULT_RIGHT);
        assert_eq!(placement.width, 320.0);
        assert_eq!(placement.height, 412.0);
        assert_eq!(placement.x, 1584.0); // 1920 - 16 - 320
        assert_eq!(placement.y, 348.0); // reserve 336 + 12 gap
        assert!(placement.y >= killfeed_reserve(screen.1));
        // bottom stays well above the ability/ammo HUD
        assert!(placement.y + placement.height < screen.1 * 0.75);
    }

    #[test]
    fn default_dock_clears_the_kill_feed_at_1440p() {
        let screen = (2560.0, 1440.0);
        let placement = place(screen.0, screen.1, DEFAULT_TOP, DEFAULT_RIGHT);
        assert_eq!(placement.x, 2224.0);
        assert_eq!(killfeed_reserve(screen.1), 448.0);
        assert_eq!(placement.y, 460.0); // the 348 default is clamped down
        assert!(placement.y + placement.height < screen.1 * 0.75);
    }

    #[test]
    fn the_panel_can_never_be_dragged_onto_the_kill_feed() {
        for height in [720.0, 1080.0, 1440.0, 2160.0] {
            let placement = place(2560.0, height, 0, DEFAULT_RIGHT);
            assert!(
                placement.y >= killfeed_reserve(height),
                "panel entered the kill feed on a {height}px screen"
            );
        }
    }

    #[test]
    fn the_panel_never_intersects_the_kill_feed() {
        for (width, height) in [
            (1920.0, 1080.0),
            (2560.0, 1440.0),
            (1280.0, 720.0),
            (3440.0, 1440.0),
        ] {
            let (kx, ky, kw, kh) = killfeed_zone(width, height);
            for top in [0, 100, DEFAULT_TOP, 400, 900, u32::MAX] {
                for right in [0, 16, 200, u32::MAX] {
                    let p = place(width, height, top, right);
                    let overlaps =
                        p.x < kx + kw && p.x + p.width > kx && p.y < ky + kh && p.y + p.height > ky;
                    assert!(
                        !overlaps,
                        "panel overlaps the kill feed at {width}x{height} (top {top}, right {right})"
                    );
                }
            }
        }
    }

    #[test]
    fn the_panel_stays_on_screen() {
        let placement = place(1920.0, 1080.0, u32::MAX, u32::MAX);
        let natural = natural_height();
        assert_eq!(placement.y, 1080.0 - 16.0 - natural);
        assert_eq!(placement.x, 0.0);
        let tiny = place(320.0, 480.0, 0, 0);
        assert!(tiny.width <= 288.0);
        assert!(tiny.height <= 192.0);
        assert!(tiny.x >= 0.0 && tiny.y >= 0.0);
    }

    #[test]
    fn height_never_exceeds_the_budget() {
        for height in [600.0, 720.0, 1080.0, 1440.0] {
            let placement = place(1920.0, height, DEFAULT_TOP, DEFAULT_RIGHT);
            assert!(placement.height <= height * MAX_HEIGHT_RATIO);
        }
    }
}
