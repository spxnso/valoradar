//! Game-mode registry: what a queue is called and which stats make sense in it.
//!
//! Riot identifies a mode three ways, and all three show up in practice:
//! * `queueID` — `competitive`, `deathmatch`, `abilitydraftarena`, …
//! * `gameMode` — a blueprint path such as
//!   `/Game/GameModes/Bomb/BombGameMode.BombGameMode_C`.
//! * `isRanked` — whether an RR ladder applies.
//!
//! The registry is data-driven on purpose: a new queue id must never break the
//! overlay, it only falls back to the generic column set (K/D · HS · PEAK) and is
//! reported once through [`ModeInfo::known`] so the engine can log it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::util::json_bool;

/// One stat column after the player name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StatColumn {
    /// Ranked rating (ranked queues only).
    Rr,
    /// Account level: the stand-in for RR where no ladder exists.
    Level,
    /// Kills per death over the recent games.
    Kd,
    /// Win rate over the recent games. No overlay column set declares it since
    /// the peak badge took its slot; the dashboard still renders it.
    WinRate,
    /// Headshot share.
    Hs,
    /// Peak rank: the highest tier reached, rendered as a badge with icon.
    Peak,
    /// Raw kills: the score a deathmatch-style mode actually ranks on.
    Kills,
    /// Placement in a battle-royale style payload, when the mode reports one.
    Placement,
}

/// Everything the UI needs to know about a mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeInfo {
    /// Canonical queue id (`competitive`, `deathmatch`, …) or Riot's raw value.
    pub queue: String,
    /// Display name.
    pub name: String,
    /// True when RR applies.
    pub ranked: bool,
    /// True when players are split into two teams.
    pub team_based: bool,
    /// Columns to render, in order.
    pub columns: Vec<StatColumn>,
    /// False when the queue id was not in the registry (the engine logs it).
    pub known: bool,
}

impl Default for ModeInfo {
    /// What the overlay renders before the first payload arrives.
    fn default() -> Self {
        registry_spec("competitive")
            .map(|spec| spec.view("competitive"))
            .unwrap_or_else(|| generic("competitive"))
    }
}

impl ModeInfo {
    /// True when a rank badge is meaningful in this mode.
    pub fn shows_rank(&self) -> bool {
        self.ranked
    }

    /// True when the mode reports kills as its own score.
    pub fn scores_kills(&self) -> bool {
        self.columns.contains(&StatColumn::Kills)
    }
}

/// The column sets, in one place so a mode cannot drift from its declaration.
/// Ranked rows: RR · K/D · HS · PEAK. Win rate yielded its slot to the peak
/// badge (the dashboard still shows it): the panel is fixed at 320 px, so a
/// fifth stat column would truncate every Riot ID.
const RANKED: &[StatColumn] = &[
    StatColumn::Rr,
    StatColumn::Kd,
    StatColumn::Hs,
    StatColumn::Peak,
];
const CASUAL: &[StatColumn] = &[
    StatColumn::Level,
    StatColumn::Kd,
    StatColumn::Hs,
    StatColumn::Peak,
];
const SCORE_ONLY: &[StatColumn] = &[
    StatColumn::Kills,
    StatColumn::Kd,
    StatColumn::Hs,
    StatColumn::Peak,
];
/// The documented fallback for a queue nobody registered: only the stats every
/// payload carries. No level, because a brand-new mode may not report one.
const GENERIC: &[StatColumn] = &[StatColumn::Kd, StatColumn::Hs, StatColumn::Peak];

/// One registered mode.
#[derive(Debug, Clone, Copy)]
pub struct ModeSpec {
    /// Queue id exactly as Riot spells it in `queueID`.
    pub queue: &'static str,
    /// Display name.
    pub name: &'static str,
    /// Whether an RR ladder applies.
    pub ranked: bool,
    /// Whether the mode is played in two teams.
    pub team_based: bool,
    /// Columns shown per row.
    pub columns: &'static [StatColumn],
}

impl ModeSpec {
    /// Builds the serialisable view for this mode.
    pub fn view(&self, queue: &str) -> ModeInfo {
        ModeInfo {
            queue: queue.to_string(),
            name: self.name.to_string(),
            ranked: self.ranked,
            team_based: self.team_based,
            columns: self.columns.to_vec(),
            known: true,
        }
    }
}

/// Every mode Valoradar knows about. Ordering is irrelevant; lookups are linear
/// over ~20 entries and only run when a match starts.
pub const MODES: &[ModeSpec] = &[
    ModeSpec {
        queue: "competitive",
        name: "Competitive",
        ranked: true,
        team_based: true,
        columns: RANKED,
    },
    ModeSpec {
        queue: "premier",
        name: "Premier",
        ranked: true,
        team_based: true,
        columns: RANKED,
    },
    ModeSpec {
        queue: "unrated",
        name: "Unrated",
        ranked: false,
        team_based: true,
        columns: CASUAL,
    },
    ModeSpec {
        queue: "swiftplay",
        name: "Swiftplay",
        ranked: false,
        team_based: true,
        columns: CASUAL,
    },
    ModeSpec {
        queue: "spikerush",
        name: "Spike Rush",
        ranked: false,
        team_based: true,
        columns: CASUAL,
    },
    ModeSpec {
        queue: "escalation",
        name: "Escalation",
        ranked: false,
        team_based: true,
        columns: CASUAL,
    },
    ModeSpec {
        queue: "oneforall",
        name: "One for All",
        ranked: false,
        team_based: true,
        columns: CASUAL,
    },
    ModeSpec {
        queue: "retake",
        name: "Retake",
        ranked: false,
        team_based: true,
        columns: CASUAL,
    },
    ModeSpec {
        queue: "replication",
        name: "Replication",
        ranked: false,
        team_based: true,
        columns: CASUAL,
    },
    ModeSpec {
        queue: "skirmish2v2",
        name: "Skirmish 2v2",
        ranked: false,
        team_based: true,
        columns: SCORE_ONLY,
    },
    // The Skirmish blueprints name the family, never the format (1v1, 2v2, …),
    // and a live match reports nothing but that blueprint. The family ids
    // therefore carry the family name: one Skirmish match is rendered as
    // "Skirmish" rather than invented as a 2v2, and a queue id learned during
    // agent select (`skirmish2v2`) still names the exact format.
    ModeSpec {
        queue: "skirmish",
        name: "Skirmish",
        ranked: false,
        team_based: true,
        columns: SCORE_ONLY,
    },
    ModeSpec {
        queue: "skirmishascension",
        name: "Skirmish: Ascension",
        ranked: false,
        team_based: true,
        columns: SCORE_ONLY,
    },
    // Deathmatch has no rounds, no teams and no ladder: kills are the score.
    ModeSpec {
        queue: "deathmatch",
        name: "Deathmatch",
        ranked: false,
        team_based: false,
        columns: SCORE_ONLY,
    },
    // Riot's queue id for Team Deathmatch is `hurm`; both spellings are accepted.
    ModeSpec {
        queue: "hurm",
        name: "Team Deathmatch",
        ranked: false,
        team_based: true,
        columns: SCORE_ONLY,
    },
    ModeSpec {
        queue: "teamdeathmatch",
        name: "Team Deathmatch",
        ranked: false,
        team_based: true,
        columns: SCORE_ONLY,
    },
    // Gauntlet-style modes report kills and placements in the match payload;
    // whatever is missing is dropped by the row renderer (never rendered as 0).
    ModeSpec {
        queue: "gauntlet",
        name: "Gauntlet",
        ranked: false,
        team_based: false,
        columns: SCORE_ONLY,
    },
    ModeSpec {
        // Arena payloads carry up to eight `Team_N` labels, so the roster is
        // rendered as one list instead of the two-column allies/enemies split.
        queue: "abilitydraftarena",
        name: "Ability Draft Arena",
        ranked: false,
        team_based: false,
        columns: SCORE_ONLY,
    },
    ModeSpec {
        queue: "snowballfight",
        name: "Snowball Fight",
        ranked: false,
        team_based: true,
        columns: CASUAL,
    },
    ModeSpec {
        queue: "custom",
        name: "Custom",
        ranked: false,
        team_based: true,
        columns: CASUAL,
    },
];

/// Looks up a queue id, case-insensitively.
pub fn registry_spec(queue: &str) -> Option<&'static ModeSpec> {
    let queue = queue.trim();
    if queue.is_empty() {
        return None;
    }
    MODES
        .iter()
        .find(|spec| spec.queue.eq_ignore_ascii_case(queue))
}

/// Falls back to the documented generic set for an unregistered queue.
fn generic(queue: &str) -> ModeInfo {
    ModeInfo {
        queue: queue.to_string(),
        name: prettify(queue),
        ranked: false,
        team_based: false,
        columns: GENERIC.to_vec(),
        known: false,
    }
}

/// Turns a raw queue id into something readable: `future_mode_9000` -> `Future Mode 9000`.
fn prettify(queue: &str) -> String {
    if queue.is_empty() {
        return "Unknown mode".to_string();
    }
    let mut out = String::with_capacity(queue.len() + 2);
    let mut capital = true;
    for ch in queue.chars() {
        if ch == '_' || ch == '-' || ch == ' ' {
            if !out.ends_with(' ') {
                out.push(' ');
            }
            capital = true;
            continue;
        }
        if ch.is_uppercase() && !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
        if capital {
            out.extend(ch.to_uppercase());
            capital = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// Maps a `gameMode` blueprint path to a queue id.
///
/// `/Game/GameModes/Bomb/BombGameMode.BombGameMode_C` -> `competitive` is *not*
/// derivable, so this only handles the modes whose blueprint names the queue
/// unambiguously (deathmatch, …). Skirmish is the exception that returns a
/// family id, because its blueprint names the mode but never the format.
/// Everything else keeps its `queueID`.
fn queue_from_game_mode(raw: &str) -> Option<&'static str> {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("hurm") {
        // Team deathmatch ships as `HURMGameMode`; it never contains "deathmatch".
        Some("hurm")
    } else if lower.contains("gungame") {
        Some("escalation")
    } else if lower.contains("deathmatch") && lower.contains("team") {
        Some("hurm")
    } else if lower.contains("deathmatch") {
        Some("deathmatch")
    } else if lower.contains("gauntlet") {
        Some("gauntlet")
    } else if lower.contains("abilitydraft") {
        Some("abilitydraftarena")
    } else if lower.contains("skirmishascension") {
        Some("skirmishascension")
    } else if lower.contains("skirmish") {
        // `/Game/GameModes/Skirmish/SkirmishGameMode.SkirmishGameMode_C`: the
        // only mode marker a Duel-map match ever sends, and the one place a
        // Skirmish match used to come out as `Unknown mode`.
        Some("skirmish")
    } else if lower.contains("swiftplay") {
        Some("swiftplay")
    } else if lower.contains("spikerush") {
        Some("spikerush")
    } else if lower.contains("escalation") {
        Some("escalation")
    } else if lower.contains("oneforall") {
        Some("oneforall")
    } else if lower.contains("bomb") || lower.contains("bombgamemode") {
        Some("unrated")
    } else {
        None
    }
}

/// Reads the queue id out of a pregame, core-game or match-details payload.
pub fn queue_of(value: &Value) -> String {
    let candidates = [
        &["matchInfo", "queueID"][..],
        &["QueueID"][..],
        &["queueID"][..],
        &["queueId"][..],
        &["MatchInfo", "QueueID"][..],
    ];
    for path in candidates {
        if let Some(queue) = super::util::json_path(value, path)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|queue| !queue.is_empty())
        {
            return queue.to_string();
        }
    }
    String::new()
}

/// Reads the `gameMode` blueprint path, if the payload has one.
pub fn game_mode_of(value: &Value) -> String {
    let candidates = [
        &["matchInfo", "gameMode"][..],
        &["GameMode"][..],
        &["gameMode"][..],
        // Core-game responses carry no queue id at all: only `ModeID`, e.g.
        // `/Game/GameModes/HURM/HURMGameMode.HURMGameMode_C`.
        &["ModeID"][..],
        &["ModeId"][..],
        &["modeId"][..],
    ];
    for path in candidates {
        if let Some(mode) = super::util::json_path(value, path)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|mode| !mode.is_empty())
        {
            return mode.to_string();
        }
    }
    String::new()
}

/// True when the payload marks the match as ranked.
pub fn is_ranked(value: &Value) -> bool {
    super::util::json_path(value, &["matchInfo", "isRanked"])
        .and_then(Value::as_bool)
        .unwrap_or_else(|| json_bool(value, "IsRanked"))
}

/// Resolves the mode of a lobby or match payload.
///
/// Order: explicit `queueID` -> `gameMode` blueprint -> the ranked flag. A queue
/// the registry does not know still gets a name and the generic columns; the
/// caller reports `known == false` once instead of logging per poll.
pub fn detect(value: &Value) -> ModeInfo {
    let queue = queue_of(value);
    let blueprint = game_mode_of(value);
    if let Some(spec) = registry_spec(&queue) {
        let mut view = spec.view(&queue);
        // A ranked payload in an unranked queue (rare: customs) keeps RR hidden,
        // but the reverse (a ranked match in a queue we think is casual) is a
        // registry gap, so trust the payload there.
        if is_ranked(value) && !view.ranked {
            view.ranked = true;
            view.columns = RANKED.to_vec();
        }
        return view;
    }
    if let Some(queue) = queue_from_game_mode(&blueprint) {
        if let Some(spec) = registry_spec(queue) {
            let mut view = spec.view(queue);
            if is_ranked(value) && !view.ranked {
                view.ranked = true;
                view.columns = RANKED.to_vec();
            }
            return view;
        }
    }
    let mut view = generic(&queue);
    if is_ranked(value) {
        view.ranked = true;
        view.columns = RANKED.to_vec();
        view.known = registry_spec("competitive").is_some();
    }
    view
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn competitive_uses_the_ranked_columns_in_order() {
        let info = detect(&json!({"matchInfo": {"queueID": "competitive", "isRanked": true}}));
        assert_eq!(info.queue, "competitive");
        assert_eq!(info.name, "Competitive");
        assert!(info.ranked && info.team_based && info.known);
        assert_eq!(
            info.columns,
            vec![
                StatColumn::Rr,
                StatColumn::Kd,
                StatColumn::Hs,
                StatColumn::Peak
            ]
        );
        assert!(!info.scores_kills());
    }

    #[test]
    fn unrated_swaps_rr_for_the_account_level() {
        for queue in ["unrated", "swiftplay", "spikerush"] {
            let info = detect(&json!({"QueueID": queue}));
            assert!(!info.ranked, "{queue} has no ladder");
            assert!(!info.columns.contains(&StatColumn::Rr));
            assert!(info.columns.contains(&StatColumn::Level));
            assert!(info.columns.contains(&StatColumn::Hs));
            assert!(info.columns.contains(&StatColumn::Peak));
            assert!(info.known);
        }
    }

    #[test]
    fn deathmatch_drops_rr_and_the_team_split() {
        let info = detect(&json!({"matchInfo": {"queueID": "deathmatch", "isRanked": false}}));
        assert!(!info.ranked && !info.team_based);
        assert_eq!(
            info.columns,
            vec![
                StatColumn::Kills,
                StatColumn::Kd,
                StatColumn::Hs,
                StatColumn::Peak
            ]
        );
        assert!(info.scores_kills());
        assert!(info.known);
    }

    #[test]
    fn team_deathmatch_answers_to_both_spellings() {
        for queue in ["hurm", "teamdeathmatch"] {
            let info = detect(&json!({"matchInfo": {"queueID": queue}}));
            assert_eq!(info.name, "Team Deathmatch");
            assert!(info.team_based);
            assert!(matches!(
                info.columns.as_slice(),
                [
                    StatColumn::Kills,
                    StatColumn::Kd,
                    StatColumn::Hs,
                    StatColumn::Peak
                ]
            ));
        }
    }

    #[test]
    fn new_modes_seen_live_resolve_to_their_own_names() {
        let draft =
            detect(&json!({"matchInfo": {"queueID": "abilitydraftarena", "isRanked": false}}));
        assert_eq!(draft.name, "Ability Draft Arena");
        assert!(draft.known);
        let skirmish = detect(&json!({"QueueID": "skirmish2v2"}));
        assert_eq!(skirmish.name, "Skirmish 2v2");
        assert!(skirmish.known);
    }

    #[test]
    fn an_unknown_queue_falls_back_without_breaking() {
        let info = detect(&json!({"matchInfo": {"queueID": "future_mode_9000"}}));
        assert!(
            !info.known,
            "unknown queues are reported so the engine logs them"
        );
        assert_eq!(info.name, "Future Mode 9000");
        assert!(info.columns.contains(&StatColumn::Kd));
        assert!(info.columns.contains(&StatColumn::Hs));
        assert!(info.columns.contains(&StatColumn::Peak));
        assert!(!info.columns.contains(&StatColumn::Rr));
        assert_eq!(
            info.columns,
            GENERIC.to_vec(),
            "the fallback is exactly the documented generic set"
        );
    }

    #[test]
    fn game_mode_blueprints_name_the_queue_when_queue_id_is_missing() {
        let dm = detect(&json!({
            "matchInfo": {"gameMode": "/Game/GameModes/Deathmatch/DeathmatchGameMode.DeathmatchGameMode_C"}
        }));
        assert_eq!(dm.queue, "deathmatch");
        let bomb = detect(&json!({
            "gameMode": "/Game/GameModes/Bomb/BombGameMode.BombGameMode_C"
        }));
        assert_eq!(bomb.queue, "unrated");
        assert!(!bomb.ranked);
    }

    #[test]
    fn a_ranked_payload_forces_the_rr_column_even_in_a_casual_queue() {
        let info = detect(&json!({"QueueID": "custom", "IsRanked": true}));
        assert!(info.ranked);
        assert_eq!(info.columns.first(), Some(&StatColumn::Rr));
    }

    #[test]
    fn core_game_mode_id_resolves_the_queue() {
        // A real core-game response has no `queueID` at all, only `ModeID`.
        let hurm = detect(&json!({
            "MatchID": "m",
            "ModeID": "/Game/GameModes/HURM/HURMGameMode.HURMGameMode_C"
        }));
        assert_eq!(hurm.queue, "hurm");
        assert!(hurm.known && hurm.team_based && !hurm.ranked);

        let dm = detect(
            &json!({"ModeID": "/Game/GameModes/Deathmatch/DeathmatchGameMode.DeathmatchGameMode_C"}),
        );
        assert_eq!(dm.queue, "deathmatch");
        assert!(!dm.team_based);

        // `Bomb` covers both ranked and unranked, which is exactly why the
        // engine prefers the queue learned during agent select.
        let bomb = detect(&json!({"ModeID": "/Game/GameModes/Bomb/BombGameMode.BombGameMode_C"}));
        assert_eq!(bomb.queue, "unrated");
        assert!(
            queue_of(&json!({"ModeID": "/Game/GameModes/Bomb/BombGameMode.BombGameMode_C"}))
                .is_empty()
        );

        let gauntlet = detect(
            &json!({"ModeID": "/Game/GameModes/Gauntlet/GauntletGameMode.GauntletGameMode_C"}),
        );
        assert_eq!(gauntlet.queue, "gauntlet");
    }

    #[test]
    fn a_live_skirmish_match_resolves_through_its_blueprint() {
        // Verbatim from a Duel_3 match (`/Game/Maps/Duel/Duel_3/Skirmish_C`):
        // the payload carries no queue id at all, so the blueprint is the only
        // mode marker there is.
        let skirmish = detect(&json!({
            "MatchID": "48de295e-0526-46e6-b1e1-1a08eb13bed1",
            "ModeID": "/Game/GameModes/Skirmish/SkirmishGameMode.SkirmishGameMode_C"
        }));
        assert_eq!(skirmish.queue, "skirmish");
        assert_eq!(skirmish.name, "Skirmish");
        assert!(skirmish.known);
        assert!(skirmish.team_based && !skirmish.ranked);

        // The sibling blueprint must not be swallowed by the plain Skirmish arm.
        let ascension = detect(&json!({
            "ModeID": "/Game/GameModes/SkirmishAscension/SkirmishAscensionGameMode.SkirmishAscensionGameMode_C"
        }));
        assert_eq!(ascension.queue, "skirmishascension");
        assert_eq!(ascension.name, "Skirmish: Ascension");
        assert!(ascension.known);

        // An explicit queue id still wins: agent select knows the format, the
        // blueprint never does.
        let precise = detect(&json!({
            "QueueID": "skirmish2v2",
            "ModeID": "/Game/GameModes/Skirmish/SkirmishGameMode.SkirmishGameMode_C"
        }));
        assert_eq!(precise.queue, "skirmish2v2");
        assert_eq!(precise.name, "Skirmish 2v2");

        // A blueprint outside the registry still degrades instead of guessing,
        // and a presumably malformed one must not be read as a mode either.
        let range = detect(&json!({
            "ModeID": "/Game/GameModes/Range/RangeGameMode.RangeGameMode_C"
        }));
        assert!(!range.known);
        assert_eq!(range.name, "Unknown mode");
        assert!(!detect(&json!({"ModeID": "", "QueueID": "  "})).known);
    }

    #[test]
    fn empty_payloads_resolve_to_the_generic_set() {
        let info = detect(&json!({}));
        assert!(!info.known);
        assert_eq!(info.name, "Unknown mode");
        assert_eq!(ModeInfo::default().name, "Competitive");
    }
}
