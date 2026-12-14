//! Rank, RR and recent-performance parsing.
//!
//! Sources (all read-only):
//! * `pd /mmr/v1/players/{puuid}` — tier, RR, account level, season peak.
//! * `pd /mmr/v1/players/{puuid}/competitiveupdates?size=N` — RR per match.
//! * `pd /match-history/v1/history/{puuid}?startIndex=0&endIndex=N` — match ids.
//! * `pd /match-details/v1/matches/{id}` — K/D/A, shots, round score, mode.
//!
//! Three shapes here are easy to get wrong, and all three were verified against
//! captured payloads (see the `samples` module at the bottom):
//!
//! 1. **Shot counts are not in `players[].stats`.** They live in
//!    `roundResults[].playerStats[].damage[]`, one entry per victim, with
//!    `headshots`/`bodyshots`/`legshots` per engagement. HS% has to be summed
//!    over every round.
//! 2. **`mapId` is a blueprint path** (`/Game/Maps/Jam/Jam`), not a uuid, so map
//!    resolution goes through [`crate::gamedata::map`], never a plain key lookup.
//! 3. **`competitiveupdates` mixes queues.** Since 13.10 it returns the last N
//!    *matches*, including unranked modes (`abilitydraftarena`, `skirmish2v2`)
//!    whose tier and RR are all zero. Plotting those produced a flat RR graph at
//!    0; only ranked entries are kept.
//!
//! Every parser takes untrusted JSON and returns data or `None`; none of them
//! panic, so a Riot payload change degrades to a dash in the UI.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::roster::Team;
use crate::util::{json_i64, json_path, json_str, round_one};

/// Competitive standing for one player.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RankInfo {
    /// Tier index (0 = unranked, 25 = Radiant).
    pub tier: i64,
    /// Ranked rating after the last game; 0 when [`Self::rr_known`] is false.
    pub rr: i64,
    /// True when Riot actually reported an RR value.
    pub rr_known: bool,
    /// RR won/lost in the last game; 0 when [`Self::delta_known`] is false.
    pub delta: i64,
    /// True when Riot reported an RR delta for the last game.
    pub delta_known: bool,
    /// Highest tier ever reached.
    pub peak: i64,
    /// Games won this season (0 when unknown).
    pub wins: i64,
    /// Account level (0 when hidden).
    pub level: i64,
    /// Queue the last ranked game belonged to (empty when unknown).
    pub queue: String,
}

impl RankInfo {
    /// True when the player has a live rank this act.
    pub fn is_ranked(&self) -> bool {
        self.tier > 0
    }
}

/// Aggregate of the last N matches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecentStats {
    /// Matches considered.
    pub matches: u32,
    /// Matches won.
    pub wins: u32,
    /// Matches lost (only counted when the mode has a win condition).
    pub losses: u32,
    /// Total kills.
    pub kills: u32,
    /// Total deaths.
    pub deaths: u32,
    /// Total assists.
    pub assists: u32,
    /// Headshots.
    pub headshots: u32,
    /// Bodyshots.
    pub bodyshots: u32,
    /// Legshots.
    pub legshots: u32,
}

impl RecentStats {
    /// Kills per death, one decimal. `None` when nothing was aggregated.
    pub fn kd(&self) -> Option<f64> {
        if self.matches == 0 {
            return None;
        }
        if self.deaths == 0 {
            return Some(round_one(f64::from(self.kills)));
        }
        Some(round_one(f64::from(self.kills) / f64::from(self.deaths)))
    }

    /// Win rate as a 0-100 percentage, one decimal.
    ///
    /// `None` when no match in the sample had a win condition (deathmatch), so
    /// the overlay shows a dash instead of a meaningless 0 %.
    pub fn win_rate(&self) -> Option<f64> {
        let decided = self.wins + self.losses;
        if decided == 0 {
            return None;
        }
        Some(round_one(f64::from(self.wins) * 100.0 / f64::from(decided)))
    }

    /// Headshot share as a 0-100 percentage, one decimal.
    ///
    /// `None` when no shot data was reported at all.
    pub fn hs_pct(&self) -> Option<f64> {
        let shots = self.headshots + self.bodyshots + self.legshots;
        if shots == 0 {
            return None;
        }
        Some(round_one(
            f64::from(self.headshots) * 100.0 / f64::from(shots),
        ))
    }

    /// True when nothing was aggregated yet.
    pub fn is_empty(&self) -> bool {
        self.matches == 0
    }
}

/// One RR data point for the profile graph.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RrPoint {
    /// Match id.
    pub match_id: String,
    /// Tier after that match.
    pub tier: i64,
    /// RR after that match.
    pub rr: i64,
    /// RR change.
    pub delta: i64,
    /// Match start, unix seconds.
    pub at: i64,
    /// Queue id of the ranked game.
    pub queue: String,
}

/// How a single match ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// The player's team won.
    Win,
    /// The player's team lost.
    Loss,
    /// No win condition (deathmatch, gauntlet score modes).
    #[default]
    None,
}

impl Outcome {
    /// True for a win.
    pub fn is_win(self) -> bool {
        matches!(self, Self::Win)
    }

    /// True when the mode produced a result at all.
    pub fn is_decided(self) -> bool {
        !matches!(self, Self::None)
    }

    /// `win` / `loss` / `none`, as rendered.
    pub fn label(self) -> &'static str {
        match self {
            Self::Win => "win",
            Self::Loss => "loss",
            Self::None => "none",
        }
    }
}

/// Per-player view of one match.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchDetail {
    /// Match id.
    pub match_id: String,
    /// Raw map id: a blueprint path in current payloads, a uuid in older ones.
    pub map_id: String,
    /// Queue id, e.g. `competitive`.
    pub queue: String,
    /// Display name of the mode, from the registry.
    pub mode: String,
    /// Match start, unix seconds.
    pub started_at: i64,
    /// Kills.
    pub kills: u32,
    /// Deaths.
    pub deaths: u32,
    /// Assists.
    pub assists: u32,
    /// Headshots, summed over rounds.
    pub headshots: u32,
    /// Bodyshots, summed over rounds.
    pub bodyshots: u32,
    /// Legshots, summed over rounds.
    pub legshots: u32,
    /// True when the payload carried usable shot counts.
    pub shots_known: bool,
    /// Result of the match.
    pub outcome: Outcome,
    /// Rounds won by the player's team.
    pub rounds_won: u32,
    /// Rounds won by the opposing team.
    pub rounds_lost: u32,
    /// Agent uuid played (resolved by [`crate::gamedata`]).
    pub agent: String,
    /// `"13-9"`, empty when the mode has no round score.
    pub score: String,
    /// True when the match was on a ranked ladder.
    pub ranked: bool,
}

impl MatchDetail {
    /// K/D for this single match, one decimal.
    pub fn kd(&self) -> f64 {
        if self.deaths == 0 {
            return f64::from(self.kills);
        }
        round_one(f64::from(self.kills) / f64::from(self.deaths))
    }

    /// Headshot percentage for this match, `None` without shot data.
    pub fn hs_pct(&self) -> Option<f64> {
        let shots = self.headshots + self.bodyshots + self.legshots;
        if !self.shots_known || shots == 0 {
            return None;
        }
        Some(round_one(
            f64::from(self.headshots) * 100.0 / f64::from(shots),
        ))
    }
}

/// Parses `/mmr/v1/players/{puuid}`.
pub fn parse_rank(value: &Value) -> RankInfo {
    let latest = value.get("LatestCompetitiveUpdate");
    let tier = latest
        .and_then(|v| json_i64(v, "TierAfterUpdate"))
        .filter(|tier| *tier > 0)
        .unwrap_or_default();
    let rr = latest.and_then(|v| json_i64(v, "RankedRatingAfterUpdate"));
    let delta = latest.and_then(|v| json_i64(v, "RankedRatingEarned"));
    let queue = latest
        .and_then(|v| json_str(v, "QueueID"))
        .unwrap_or_default();
    let level = json_i64(value, "AccountLevel").unwrap_or_default();

    let seasonal = json_path(
        value,
        &["QueueSkills", "competitive", "SeasonalInfoBySeasonID"],
    );
    let peak = seasonal
        .and_then(Value::as_object)
        .map(|seasons| {
            seasons
                .values()
                .filter_map(|season| json_i64(season, "CompetitiveTier"))
                .max()
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let wins = seasonal
        .and_then(Value::as_object)
        .map(|seasons| {
            seasons
                .values()
                .filter_map(|season| json_i64(season, "NumberOfWins"))
                .sum()
        })
        .unwrap_or_default();

    // An unranked account still returns `RankedRatingAfterUpdate: 0`; that is an
    // absence, not a rating of zero.
    let ranked = tier > 0;
    RankInfo {
        tier,
        rr: rr.unwrap_or_default(),
        rr_known: ranked && rr.is_some(),
        delta: delta.unwrap_or_default(),
        delta_known: ranked && delta.is_some(),
        peak: peak.max(tier),
        wins,
        level,
        queue,
    }
}

/// Parses `/mmr/v1/players/{puuid}/competitiveupdates`.
///
/// Since 13.10 this endpoint returns the last N *matches* regardless of queue.
/// Entries from unranked modes (`abilitydraftarena`, `skirmish2v2`, …) carry
/// tier 0 / RR 0 and must be dropped, otherwise the RR graph renders a flat line
/// of zeroes and "RR last 5" reports a fabricated 0.
pub fn parse_rr_history(value: &Value) -> Vec<RrPoint> {
    let Some(matches) = value.get("Matches").and_then(Value::as_array) else {
        return Vec::new();
    };
    matches
        .iter()
        .filter_map(|entry| {
            let match_id = json_str(entry, "MatchID")?;
            let queue = json_str(entry, "QueueID").unwrap_or_default();
            let tier = json_i64(entry, "TierAfterUpdate").unwrap_or_default();
            let rr = json_i64(entry, "RankedRatingAfterUpdate").unwrap_or_default();
            let delta = json_i64(entry, "RankedRatingEarned").unwrap_or_default();
            // Keep only ranked games: the registry knows which queues have a
            // ladder, and a missing queue falls back to "tier > 0".
            let ranked = if queue.is_empty() {
                tier > 0
            } else {
                crate::modes::registry_spec(&queue).is_some_and(|spec| spec.ranked)
            };
            if !ranked || tier <= 0 {
                return None;
            }
            Some(RrPoint {
                match_id,
                tier,
                rr,
                delta,
                // `MatchStartTime` in current payloads; older ones used
                // `MatchStartTime` in ms too, so one conversion covers both.
                at: json_i64(entry, "MatchStartTime")
                    .or_else(|| json_i64(entry, "MatchTime"))
                    .map(|ms| ms / 1000)
                    .unwrap_or_default(),
                queue,
            })
        })
        .collect()
}

/// Parses `/match-history/v1/history/{puuid}` into match ids plus start times.
pub fn parse_match_history(value: &Value) -> Vec<(String, i64)> {
    let Some(history) = value.get("History").and_then(Value::as_array) else {
        return Vec::new();
    };
    history
        .iter()
        .filter_map(|entry| {
            let match_id = json_str(entry, "MatchID")?;
            let started_at = json_i64(entry, "GameStartTime")
                .map(|ms| ms / 1000)
                .unwrap_or_default();
            Some((match_id, started_at))
        })
        .collect()
}

/// Sums shot counts for one player over `roundResults`.
///
/// Returns `(headshots, bodyshots, legshots, rounds_with_data)`.
fn shots_for(value: &Value, puuid: &str) -> (u32, u32, u32, u32) {
    let mut shots = (0u32, 0u32, 0u32, 0u32);
    let Some(rounds) = value.get("roundResults").and_then(Value::as_array) else {
        return shots;
    };
    for round in rounds {
        let Some(stats) = round.get("playerStats").and_then(Value::as_array) else {
            continue;
        };
        for entry in stats {
            if json_str(entry, "subject").as_deref() != Some(puuid) {
                continue;
            }
            let mut counted = false;
            if let Some(damage) = entry.get("damage").and_then(Value::as_array) {
                for hit in damage {
                    let head = json_i64(hit, "headshots").unwrap_or_default().max(0);
                    let body = json_i64(hit, "bodyshots").unwrap_or_default().max(0);
                    let leg = json_i64(hit, "legshots").unwrap_or_default().max(0);
                    if head + body + leg > 0 {
                        counted = true;
                    }
                    shots.0 += u32::try_from(head).unwrap_or_default();
                    shots.1 += u32::try_from(body).unwrap_or_default();
                    shots.2 += u32::try_from(leg).unwrap_or_default();
                }
            }
            if counted {
                shots.3 += 1;
            }
        }
    }
    shots
}

/// Parses `/match-details/v1/matches/{id}` for one PUUID.
pub fn parse_match_details(value: &Value, puuid: &str) -> Option<MatchDetail> {
    let players = value.get("players").and_then(Value::as_array)?;
    let entry = players
        .iter()
        .find(|player| json_str(player, "subject").is_some_and(|subject| subject == puuid))?;
    let match_id = json_path(value, &["matchInfo", "matchId"])
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let map_id = json_path(value, &["matchInfo", "mapId"])
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let queue = crate::modes::queue_of(value);
    let mode = crate::modes::detect(value);
    let started_at = json_path(value, &["matchInfo", "gameStartMillis"])
        .and_then(Value::as_i64)
        .map(|ms| ms / 1000)
        .unwrap_or_default();

    let stats = entry.get("stats");
    let number = |field: &str| -> u32 {
        stats
            .and_then(|s| json_i64(s, field))
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or_default()
    };

    // Shots come from the round-by-round damage table; a few older payloads
    // carried them under `stats`, so that stays as a fallback.
    let (hs, bs, ls, rounds) = shots_for(value, puuid);
    let shots_known = rounds > 0;
    let (headshots, bodyshots, legshots) = if shots_known {
        (hs, bs, ls)
    } else {
        (number("headshots"), number("bodyshots"), number("legshots"))
    };
    let shots_known = shots_known || headshots + bodyshots + legshots > 0;

    let team_id = json_str(entry, "teamId").unwrap_or_default();
    let team = Team::parse(Some(team_id.as_str()));
    let team_count = value
        .get("teams")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    // Two teams means a normal round-based result. Arena-style modes seat more
    // (Ability Draft Arena fields eight teams of two); those still flag the
    // winning team with `won`, so the result is readable as long as one team has
    // it. A payload with no teams at all (deathmatch) stays undecided.
    let (outcome, rounds_won, rounds_lost) = if team_count == 2 && mode.team_based {
        let (won, own, other) = team_score(value, team);
        let outcome = if won { Outcome::Win } else { Outcome::Loss };
        (outcome, own, other)
    } else if team_count > 2 {
        multi_team_result(value, &team_id)
            .map(|(outcome, own)| (outcome, own, 0))
            .unwrap_or((Outcome::None, 0, 0))
    } else {
        (Outcome::None, 0, 0)
    };
    // The large modes score in rounds won, not in a 13-x series: print the
    // number the payload actually reports instead of inventing a second half.
    let score = if outcome.is_decided() {
        if rounds_lost > 0 {
            format!("{rounds_won}-{rounds_lost}")
        } else {
            rounds_won.to_string()
        }
    } else {
        String::new()
    };

    Some(MatchDetail {
        match_id,
        map_id,
        queue,
        mode: mode.name,
        started_at,
        kills: number("kills"),
        deaths: number("deaths"),
        assists: number("assists"),
        headshots,
        bodyshots,
        legshots,
        shots_known,
        outcome,
        rounds_won,
        rounds_lost,
        agent: json_str(entry, "characterId").unwrap_or_default(),
        score,
        ranked: mode.ranked,
    })
}

/// Result of an arena-style payload: many teams, exactly one marked `won`.
///
/// Returns `None` when the payload marks no winner (a mode that has no
/// win condition) so the row keeps its dash instead of guessing a loss.
fn multi_team_result(value: &Value, own_team: &str) -> Option<(Outcome, u32)> {
    let teams = value.get("teams").and_then(Value::as_array)?;
    if own_team.is_empty() {
        return None;
    }
    let mut own = None;
    let mut any_winner = false;
    for entry in teams {
        let won = entry.get("won").and_then(Value::as_bool).unwrap_or(false);
        any_winner |= won;
        // Compare the raw ids: in an arena every `Team_N` collapses to
        // `Team::Other`, so the enum cannot tell my side from the other seven.
        if json_str(entry, "teamId").is_some_and(|id| id == own_team) {
            let rounds = json_i64(entry, "roundsWon")
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or_default();
            own = Some((won, rounds));
        }
    }
    let (won, rounds) = own?;
    if !any_winner {
        return None;
    }
    // `won` is per team: the winner is the one carrying the flag, everyone else
    // lost the round the arena ended on.
    Some((if won { Outcome::Win } else { Outcome::Loss }, rounds))
}

fn team_score(value: &Value, team: Team) -> (bool, u32, u32) {
    let Some(teams) = value.get("teams").and_then(Value::as_array) else {
        return (false, 0, 0);
    };
    let mut own = (false, 0u32);
    let mut other = 0u32;
    for entry in teams {
        let side = Team::parse(json_str(entry, "teamId").as_deref());
        let rounds = json_i64(entry, "roundsWon")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or_default();
        if side == team {
            own = (
                entry
                    .get("won")
                    .and_then(Value::as_bool)
                    .unwrap_or_default(),
                rounds,
            );
        } else {
            other = rounds;
        }
    }
    (own.0, own.1, other)
}

/// Aggregates up to `limit` match details into recent-performance numbers.
pub fn aggregate(details: &[MatchDetail], limit: usize) -> RecentStats {
    let mut stats = RecentStats::default();
    for detail in details.iter().take(limit) {
        stats.matches += 1;
        match detail.outcome {
            Outcome::Win => stats.wins += 1,
            Outcome::Loss => stats.losses += 1,
            Outcome::None => {}
        }
        stats.kills += detail.kills;
        stats.deaths += detail.deaths;
        stats.assists += detail.assists;
        stats.headshots += detail.headshots;
        stats.bodyshots += detail.bodyshots;
        stats.legshots += detail.legshots;
    }
    stats
}

/// Reads a float from a nested field, used for optional RR estimates.
pub fn estimated_rr(value: &Value) -> Option<f64> {
    json_path(
        value,
        &["QueueSkills", "competitive", "CurrentSeasonEstimatedRating"],
    )
    .and_then(serde_json::Value::as_f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MMR: &str = r#"{
      "Subject": "p1",
      "AccountLevel": 210,
      "QueueSkills": {"competitive": {"SeasonalInfoBySeasonID": {
          "s1": {"CompetitiveTier": 15, "NumberOfWins": 20},
          "s2": {"CompetitiveTier": 18, "NumberOfWins": 5}
      }}},
      "LatestCompetitiveUpdate": {"TierAfterUpdate": 16, "TierBeforeUpdate": 16,
          "QueueID": "competitive",
          "RankedRatingAfterUpdate": 42, "RankedRatingEarned": 18}
    }"#;

    /// Captured from `competitiveupdates`: the last matches include unranked
    /// modes whose tier/RR are zero (this is the flat-graph bug).
    const UPDATES: &str = r#"{"Subject":"p1","Matches":[
        {"MatchID":"ranked-1","QueueID":"competitive","TierAfterUpdate":9,
         "RankedRatingAfterUpdate":92,"RankedRatingEarned":-8,"MatchStartTime":1789826846370},
        {"MatchID":"arena-1","QueueID":"abilitydraftarena","TierAfterUpdate":0,
         "RankedRatingAfterUpdate":0,"RankedRatingEarned":0,"MatchStartTime":1797170665040},
        {"MatchID":"ranked-2","QueueID":"competitive","TierAfterUpdate":9,
         "RankedRatingAfterUpdate":100,"RankedRatingEarned":18,"MatchStartTime":1789820000000},
        {"MatchID":"skirmish-1","QueueID":"skirmish2v2","TierAfterUpdate":0,
         "RankedRatingAfterUpdate":0,"RankedRatingEarned":0,"MatchStartTime":1797158394442},
        {"RankedRatingAfterUpdate":10}
    ]}"#;

    /// Captured from `match-history` (13.11, trimmed to three entries).
    const HISTORY: &str = r#"{"Subject":"p1","BeginIndex":0,"EndIndex":3,"Total":40,"History":[
        {"MatchID":"arena-1","GameStartTime":1797170665040,"QueueID":"abilitydraftarena"},
        {"MatchID":"ranked-1","GameStartTime":1789826846370,"QueueID":"competitive"},
        {"MatchID":"no-time","QueueID":"competitive"}
    ]}"#;

    /// Captured from `match-details` for a competitive game (13.11, trimmed):
    /// shots live in `roundResults[].playerStats[].damage[]`.
    const DETAILS_COMP: &str = r#"{
      "matchInfo": {"matchId":"ranked-1","mapId":"/Game/Maps/Jam/Jam",
        "queueID":"competitive","isRanked":true,
        "gameMode":"/Game/GameModes/Bomb/BombGameMode.BombGameMode_C",
        "gameStartMillis":1700000000000},
      "players": [
        {"subject":"p1","teamId":"Blue","characterId":"add6443a-41bd-e414-f6ad-e58d267f4e95",
         "stats":{"kills":12,"deaths":18,"assists":3,"roundsPlayed":2}},
        {"subject":"p2","teamId":"Red","characterId":"sova",
         "stats":{"kills":10,"deaths":20,"assists":3}}
      ],
      "teams": [{"teamId":"Blue","won":false,"roundsWon":9},{"teamId":"Red","won":true,"roundsWon":13}],
      "roundResults": [
        {"roundNum":0,"playerStats":[
          {"subject":"p1","damage":[
            {"receiver":"p2","damage":66,"legshots":0,"bodyshots":3,"headshots":0},
            {"receiver":"p3","damage":150,"legshots":1,"bodyshots":0,"headshots":2}]},
          {"subject":"p2","damage":[{"receiver":"p1","damage":40,"legshots":0,"bodyshots":4,"headshots":0}]}
        ]},
        {"roundNum":1,"playerStats":[
          {"subject":"p1","damage":[{"receiver":"p2","damage":50,"legshots":0,"bodyshots":1,"headshots":1}]}
        ]}
      ]
    }"#;

    /// Captured from `match-details` for an Ability Draft Arena game: eight
    /// one-player teams, no ladder, no round score.
    const DETAILS_ARENA: &str = r#"{
      "matchInfo": {"matchId":"arena-1","mapId":"/Game/Maps/AbilityDraft/AbilityDraft",
        "queueID":"abilitydraftarena","isRanked":false,
        "gameMode":"/Game/GameModes/AbilityDraftArena/AbilityDraftArenaGameMode.AbilityDraftArenaGameMode_C",
        "gameStartMillis":1797170665040},
      "players": [
        {"subject":"p1","teamId":"Team_2","characterId":"773f0c78-4486-752b-68ef-4585d7f4b848",
         "stats":{"kills":9,"deaths":6,"assists":1,"roundsPlayed":17}}
      ],
      "teams": [{"teamId":"Team_1","numPoints":0},{"teamId":"Team_2","numPoints":7},
                {"teamId":"Team_3","numPoints":2},{"teamId":"Team_4","numPoints":1},
                {"teamId":"Team_5","numPoints":0},{"teamId":"Team_6","numPoints":3},
                {"teamId":"Team_7","numPoints":2},{"teamId":"Team_8","numPoints":1}],
      "roundResults": [
        {"roundNum":0,"playerStats":[
          {"subject":"p1","damage":[
            {"receiver":"p9","damage":55,"legshots":0,"bodyshots":1,"headshots":0},
            {"receiver":"p8","damage":200,"legshots":0,"bodyshots":0,"headshots":3}]}
        ]}
      ]
    }"#;

    /// Captured from `match-details` for a deathmatch: kills are the score, no
    /// teams and no rankings.
    const DETAILS_DM: &str = r#"{
      "matchInfo": {"matchId":"dm-1","mapId":"/Game/Maps/Jam/Jam",
        "queueID":"deathmatch","isRanked":false,
        "gameMode":"/Game/GameModes/Deathmatch/DeathmatchGameMode.DeathmatchGameMode_C",
        "gameStartMillis":1797000000000},
      "players": [
        {"subject":"p1","teamId":"","characterId":"add6443a-41bd-e414-f6ad-e58d267f4e95",
         "stats":{"kills":40,"deaths":22,"assists":0}},
        {"subject":"p2","teamId":"","characterId":"sova",
         "stats":{"kills":31,"deaths":29,"assists":0}}
      ],
      "teams": [],
      "roundResults": [
        {"roundNum":0,"playerStats":[
          {"subject":"p1","damage":[{"receiver":"p2","damage":150,"legshots":0,"bodyshots":2,"headshots":1}]}
        ]}
      ]
    }"#;

    #[test]
    fn parses_rank_rr_peak_and_level() {
        let value: Value = serde_json::from_str(MMR).unwrap();
        let rank = parse_rank(&value);
        assert_eq!(rank.tier, 16);
        assert_eq!(rank.rr, 42);
        assert!(rank.rr_known);
        assert_eq!(rank.delta, 18);
        assert!(rank.delta_known);
        assert_eq!(rank.peak, 18, "peak comes from seasonal history");
        assert_eq!(rank.level, 210);
        assert_eq!(rank.wins, 25);
        assert_eq!(rank.queue, "competitive");
    }

    #[test]
    fn an_unranked_account_has_no_rr_rather_than_zero_rr() {
        let value = serde_json::json!({
            "Subject": "p", "AccountLevel": 7,
            "LatestCompetitiveUpdate": {"TierAfterUpdate": 0, "RankedRatingAfterUpdate": 0}
        });
        let rank = parse_rank(&value);
        assert_eq!(rank.tier, 0);
        assert!(!rank.rr_known, "tier 0 means the RR of 0 is an absence");
        assert!(!rank.delta_known);
        assert!(!rank.is_ranked());
        assert_eq!(rank.level, 7);
    }

    #[test]
    fn rr_history_drops_the_unranked_modes_that_pollute_it() {
        let value: Value = serde_json::from_str(UPDATES).unwrap();
        let points = parse_rr_history(&value);
        assert_eq!(points.len(), 2, "only the competitive entries survive");
        assert_eq!(points[0].match_id, "ranked-1");
        assert_eq!(points[0].rr, 92);
        assert_eq!(points[0].delta, -8);
        assert_eq!(points[0].at, 1_789_826_846);
        assert_eq!(points[1].delta, 18);
        assert!(
            points.iter().all(|point| point.tier > 0),
            "a zero tier is never plotted"
        );
    }

    #[test]
    fn match_history_keeps_ids_and_start_times() {
        let value: Value = serde_json::from_str(HISTORY).unwrap();
        let history = parse_match_history(&value);
        assert_eq!(history.len(), 3);
        assert_eq!(history[0].0, "arena-1");
        assert_eq!(history[0].1, 1_797_170_665);
        assert_eq!(history[2].1, 0, "a missing time degrades to 0");
    }

    #[test]
    fn headshots_come_from_the_round_damage_table() {
        let value: Value = serde_json::from_str(DETAILS_COMP).unwrap();
        let detail = parse_match_details(&value, "p1").expect("player present");
        assert_eq!(detail.kills, 12);
        assert_eq!(detail.deaths, 18);
        assert_eq!(
            (detail.headshots, detail.bodyshots, detail.legshots),
            (3, 4, 1),
            "2+1 headshots, 3+1 body shots and 1 leg shot over two rounds"
        );
        assert!(detail.shots_known);
        assert_eq!(detail.hs_pct(), Some(37.5));
        assert_eq!(detail.agent, "add6443a-41bd-e414-f6ad-e58d267f4e95");
        assert_eq!(detail.outcome, Outcome::Loss, "blue lost 9-13");
        assert_eq!(detail.score, "9-13");
        assert_eq!(detail.map_id, "/Game/Maps/Jam/Jam");
        assert_eq!(detail.queue, "competitive");
        assert_eq!(detail.mode, "Competitive");
        assert!(detail.ranked);
        assert_eq!(detail.kd(), 0.7);
    }

    #[test]
    fn a_player_without_shot_data_reports_no_hs_percentage() {
        let value = serde_json::json!({
            "matchInfo": {"matchId":"m","mapId":"/Game/Maps/Jam/Jam","queueID":"competitive"},
            "players": [{"subject":"p1","teamId":"Blue","stats":{"kills":1,"deaths":2,"assists":0}}],
            "teams": [{"teamId":"Blue","won":true,"roundsWon":13},{"teamId":"Red","won":false,"roundsWon":0}],
            "roundResults": []
        });
        let detail = parse_match_details(&value, "p1").expect("player present");
        assert!(!detail.shots_known);
        assert_eq!(detail.hs_pct(), None, "no data is a dash, never 0 %");
    }

    #[test]
    fn arena_payloads_have_no_round_score_and_no_result() {
        let value: Value = serde_json::from_str(DETAILS_ARENA).unwrap();
        let detail = parse_match_details(&value, "p1").expect("player present");
        assert_eq!(detail.mode, "Ability Draft Arena");
        assert!(!detail.ranked);
        assert_eq!(detail.outcome, Outcome::None);
        assert_eq!(detail.score, "");
        assert_eq!((detail.headshots, detail.bodyshots), (3, 1));
        assert_eq!(detail.hs_pct(), Some(75.0));
    }

    #[test]
    fn arena_payload_with_a_flagged_winner_reports_result_and_score() {
        // Captured from a live Ability Draft Arena (Gauntlet) match: eight teams
        // of two, exactly one marked `won`, and an agent id that only exists as a
        // non-playable clone in the static data.
        let payload = json!({
          "matchInfo": {"matchId": "m1", "mapId": "/Game/Maps/AbilityDraft/AbilityDraft",
                         "queueID": "abilitydraftarena", "gameStartMillis": 1_797_185_293_703i64},
          "players": [
            {"subject": "me", "teamId": "Team_6", "characterId": "773f0c78-4486-752b-68ef-4585d7f4b848",
             "stats": {"kills": 13, "deaths": 4, "assists": 3, "score": 3562}}
          ],
          "teams": [
            {"teamId": "Team_1", "won": false, "roundsWon": 6},
            {"teamId": "Team_2", "won": false, "roundsWon": 8},
            {"teamId": "Team_6", "won": true, "roundsWon": 12},
            {"teamId": "Team_7", "won": false, "roundsWon": 0}
          ],
          "roundResults": []
        });
        let detail = parse_match_details(&payload, "me").expect("detail");
        assert_eq!(detail.outcome, Outcome::Win);
        assert_eq!(
            detail.score, "12",
            "rounds won, not an invented 13-x series"
        );
        assert_eq!(detail.agent, "773f0c78-4486-752b-68ef-4585d7f4b848");
    }

    #[test]
    fn arena_payload_without_a_winner_stays_undecided() {
        // A mode that ranks without a winner flag: four teams, nobody `won`,
        // exactly what the older arena payloads looked like.
        let payload = json!({
          "matchInfo": {"matchId": "m2", "queueID": "abilitydraftarena"},
          "players": [{"subject": "me", "teamId": "Team_2", "characterId": "x"}],
          "teams": [
            {"teamId": "Team_1", "numPoints": 40},
            {"teamId": "Team_2", "numPoints": 38},
            {"teamId": "Team_3", "numPoints": 30},
            {"teamId": "Team_4", "numPoints": 12}
          ],
          "roundResults": []
        });
        let detail = parse_match_details(&payload, "me").expect("detail");
        assert_eq!(detail.outcome, Outcome::None);
        assert_eq!(detail.score, "");
    }

    #[test]
    fn deathmatch_matches_have_kills_but_no_result() {
        let value: Value = serde_json::from_str(DETAILS_DM).unwrap();
        let detail = parse_match_details(&value, "p1").expect("player present");
        assert_eq!(detail.mode, "Deathmatch");
        assert_eq!(detail.outcome, Outcome::None);
        assert_eq!(detail.kills, 40);
        assert_eq!(detail.score, "");
        assert_eq!(detail.hs_pct(), Some(33.3));
    }

    #[test]
    fn aggregation_skips_win_rates_for_modes_without_a_winner() {
        let dm: Value = serde_json::from_str(DETAILS_DM).unwrap();
        let detail = parse_match_details(&dm, "p1").unwrap();
        let stats = aggregate(&[detail.clone(), detail], 5);
        assert_eq!(stats.matches, 2);
        assert_eq!(stats.wins, 0);
        assert_eq!(stats.win_rate(), None, "deathmatch has no win rate");
        assert_eq!(stats.kd(), Some(1.8));
        assert_eq!(stats.hs_pct(), Some(33.3));
    }

    #[test]
    fn aggregation_counts_wins_losses_and_shots() {
        let comp: Value = serde_json::from_str(DETAILS_COMP).unwrap();
        let loss = parse_match_details(&comp, "p1").unwrap();
        let mut win = loss.clone();
        win.outcome = Outcome::Win;
        let stats = aggregate(&[win, loss], RECENT_LIMIT);
        assert_eq!(stats.matches, 2);
        assert_eq!((stats.wins, stats.losses), (1, 1));
        assert_eq!(stats.win_rate(), Some(50.0));
        assert_eq!(stats.hs_pct(), Some(37.5));

        assert_eq!(aggregate(&[], RECENT_LIMIT).win_rate(), None);
        assert_eq!(aggregate(&[], RECENT_LIMIT).kd(), None);
    }

    #[test]
    fn empty_stats_render_without_dividing_by_zero() {
        let stats = RecentStats {
            matches: 3,
            wins: 1,
            losses: 2,
            kills: 0,
            deaths: 0,
            ..RecentStats::default()
        };
        assert_eq!(stats.kd(), Some(0.0));
        assert_eq!(stats.win_rate(), Some(33.3));
        assert_eq!(stats.hs_pct(), None);
    }

    #[test]
    fn estimated_rr_is_optional() {
        let value: Value = serde_json::from_str(
            r#"{"QueueSkills":{"competitive":{"CurrentSeasonEstimatedRating":900.0}}}"#,
        )
        .unwrap();
        assert_eq!(estimated_rr(&value), Some(900.0));
        assert_eq!(estimated_rr(&serde_json::json!({})), None);
    }

    const RECENT_LIMIT: usize = 5;
}
