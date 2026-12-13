//! Rank, RR and recent-performance parsing.
//!
//! Sources (all read-only):
//! * `pd /mmr/v1/players/{puuid}` - tier, RR, account level, season peak.
//! * `pd /mmr/v1/players/{puuid}/competitiveupdates?size=N` - RR per match.
//! * `pd /match-history/v1/history/{puuid}?startIndex=0&endIndex=N` - match ids.
//! * `glz /match-details/v1/matches/{id}` - K/D/A, HS%, round score.
//!
//! Every parser takes untrusted JSON and returns data or `None`; none of them
//! panic, so a Riot payload change degrades to "unknown" in the UI.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::roster::Team;
use crate::util::{json_bool, json_i64, json_path, json_str, round_one};

/// Competitive standing for one player.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankInfo {
    /// Tier index (0 = unranked, 25 = Radiant).
    pub tier: i64,
    /// Ranked rating after the last game.
    pub rr: i64,
    /// RR won/lost in the last game.
    pub delta: i64,
    /// Highest tier ever reached.
    pub peak: i64,
    /// Games won this season (0 when unknown).
    pub wins: i64,
    /// Account level (0 when hidden).
    pub level: i64,
}

/// Aggregate of the last N competitive matches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentStats {
    /// Matches considered.
    pub matches: u32,
    /// Matches won.
    pub wins: u32,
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
    /// Kills per death, one decimal.
    pub fn kd(&self) -> f64 {
        if self.deaths == 0 {
            return if self.kills == 0 {
                0.0
            } else {
                round_one(f64::from(self.kills))
            };
        }
        round_one(f64::from(self.kills) / f64::from(self.deaths))
    }

    /// Win rate as a 0-100 percentage, one decimal.
    pub fn win_rate(&self) -> f64 {
        if self.matches == 0 {
            return 0.0;
        }
        round_one(f64::from(self.wins) * 100.0 / f64::from(self.matches))
    }

    /// Headshot share as a 0-100 percentage, one decimal.
    pub fn hs_pct(&self) -> f64 {
        let shots = self.headshots + self.bodyshots + self.legshots;
        if shots == 0 {
            return 0.0;
        }
        round_one(f64::from(self.headshots) * 100.0 / f64::from(shots))
    }

    /// True when nothing was aggregated yet.
    pub fn is_empty(&self) -> bool {
        self.matches == 0
    }
}

/// One RR data point for the profile graph.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
}

/// Per-player view of one match.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchDetail {
    /// Match id.
    pub match_id: String,
    /// Map uuid (resolved to a name by the assets module).
    pub map_id: String,
    /// Queue id, e.g. `competitive`.
    pub queue: String,
    /// Match start, unix seconds.
    pub started_at: i64,
    /// Kills.
    pub kills: u32,
    /// Deaths.
    pub deaths: u32,
    /// Assists.
    pub assists: u32,
    /// Headshots.
    pub headshots: u32,
    /// Bodyshots.
    pub bodyshots: u32,
    /// Legshots.
    pub legshots: u32,
    /// True when the player's team won.
    pub won: bool,
    /// Rounds won by the player's team.
    pub rounds_won: u32,
    /// Rounds won by the opposing team.
    pub rounds_lost: u32,
    /// Agent uuid played.
    pub agent: String,
    /// `"13-9"`, empty when unknown.
    pub score: String,
}

impl MatchDetail {
    /// K/D for this single match.
    pub fn kd(&self) -> f64 {
        if self.deaths == 0 {
            return f64::from(self.kills);
        }
        round_one(f64::from(self.kills) / f64::from(self.deaths))
    }
}

/// Parses `/mmr/v1/players/{puuid}`.
pub fn parse_rank(value: &Value) -> RankInfo {
    let latest = value.get("LatestCompetitiveUpdate");
    let tier = latest
        .and_then(|v| json_i64(v, "TierAfterUpdate"))
        .filter(|tier| *tier > 0)
        .unwrap_or_default();
    let rr = latest
        .and_then(|v| json_i64(v, "RankedRatingAfterUpdate"))
        .unwrap_or_default();
    let delta = latest
        .and_then(|v| json_i64(v, "RankedRatingEarned"))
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

    RankInfo {
        tier,
        rr,
        delta,
        peak: peak.max(tier),
        wins,
        level,
    }
}

/// Parses `/mmr/v1/players/{puuid}/competitiveupdates`.
pub fn parse_rr_history(value: &Value) -> Vec<RrPoint> {
    let Some(matches) = value.get("Matches").and_then(Value::as_array) else {
        return Vec::new();
    };
    matches
        .iter()
        .filter_map(|entry| {
            let match_id = json_str(entry, "MatchID")?;
            Some(RrPoint {
                match_id,
                tier: json_i64(entry, "TierAfterUpdate").unwrap_or_default(),
                rr: json_i64(entry, "RankedRatingAfterUpdate").unwrap_or_default(),
                delta: json_i64(entry, "RankedRatingEarned").unwrap_or_default(),
                at: json_i64(entry, "MatchStartTime")
                    .map(|ms| ms / 1000)
                    .unwrap_or_default(),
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
    let queue = json_path(value, &["matchInfo", "queueID"])
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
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

    let team_id = json_str(entry, "teamId");
    let team = Team::parse(team_id.as_deref());
    let (won, rounds_won, rounds_lost) = team_score(value, team);
    let score = format!("{rounds_won}-{rounds_lost}");

    Some(MatchDetail {
        match_id,
        map_id,
        queue,
        started_at,
        kills: number("kills"),
        deaths: number("deaths"),
        assists: number("assists"),
        headshots: number("headshots"),
        bodyshots: number("bodyshots"),
        legshots: number("legshots"),
        won,
        rounds_won,
        rounds_lost,
        agent: json_str(entry, "characterId").unwrap_or_default(),
        score,
    })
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
            own = (json_bool(entry, "won"), rounds);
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
        if detail.won {
            stats.wins += 1;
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

    const MMR: &str = r#"{
      "Subject": "p1",
      "AccountLevel": 210,
      "QueueSkills": {"competitive": {"SeasonalInfoBySeasonID": {
          "s1": {"CompetitiveTier": 15, "NumberOfWins": 20},
          "s2": {"CompetitiveTier": 18, "NumberOfWins": 5}
      }}},
      "LatestCompetitiveUpdate": {"TierAfterUpdate": 16, "TierBeforeUpdate": 16,
          "RankedRatingAfterUpdate": 42, "RankedRatingEarned": 18}
    }"#;

    const UPDATES: &str = r#"{"Subject":"p1","Matches":[
        {"MatchID":"m1","TierAfterUpdate":16,"RankedRatingAfterUpdate":42,"RankedRatingEarned":18,"MatchStartTime":1700000000000},
        {"MatchID":"m2","TierAfterUpdate":15,"RankedRatingAfterUpdate":99,"RankedRatingEarned":-12,"MatchStartTime":1699999000000},
        {"RankedRatingAfterUpdate":10}
    ]}"#;

    const DETAILS: &str = r#"{
      "matchInfo": {"matchId":"m1","mapId":"map-1","queueID":"competitive","gameStartMillis":1700000000000},
      "players": [
        {"subject":"p1","teamId":"Red","characterId":"jett",
         "stats":{"kills":24,"deaths":12,"assists":5,"headshots":10,"bodyshots":30,"legshots":5}},
        {"subject":"p2","teamId":"Blue","characterId":"sova",
         "stats":{"kills":10,"deaths":20,"assists":3,"headshots":2,"bodyshots":8,"legshots":1}}
      ],
      "teams": [
        {"teamId":"Blue","won":true,"roundsWon":13},
        {"teamId":"Red","won":false,"roundsWon":9}
      ]
    }"#;

    #[test]
    fn parses_rank_rr_peak_and_level() {
        let value: Value = serde_json::from_str(MMR).unwrap();
        let rank = parse_rank(&value);
        assert_eq!(rank.tier, 16);
        assert_eq!(rank.rr, 42);
        assert_eq!(rank.delta, 18);
        assert_eq!(rank.peak, 18, "peak comes from seasonal history");
        assert_eq!(rank.level, 210);
        assert_eq!(rank.wins, 25);
    }

    #[test]
    fn unranked_player_yields_zeroes() {
        let value: Value = serde_json::from_str(r#"{"Subject":"p"}"#).unwrap();
        let rank = parse_rank(&value);
        assert_eq!(rank.tier, 0);
        assert_eq!(rank.level, 0);
        assert_eq!(rank.peak, 0);
    }

    #[test]
    fn parses_rr_history_and_skips_incomplete_entries() {
        let value: Value = serde_json::from_str(UPDATES).unwrap();
        let points = parse_rr_history(&value);
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].match_id, "m1");
        assert_eq!(points[0].at, 1_700_000_000);
        assert_eq!(points[1].delta, -12);
    }

    #[test]
    fn parses_match_history_list() {
        let value: Value = serde_json::from_str(
            r#"{"History":[{"MatchID":"a","GameStartTime":1700000000000},{"MatchID":"b"}]}"#,
        )
        .unwrap();
        let history = parse_match_history(&value);
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].0, "a");
        assert_eq!(history[0].1, 1_700_000_000);
        assert_eq!(history[1].1, 0);
    }

    #[test]
    fn parses_match_details_for_the_requested_player_only() {
        let value: Value = serde_json::from_str(DETAILS).unwrap();
        let detail = parse_match_details(&value, "p1").expect("player present");
        assert_eq!(detail.kills, 24);
        assert_eq!(detail.deaths, 12);
        assert_eq!(detail.headshots, 10);
        assert_eq!(detail.agent, "jett");
        assert!(!detail.won, "red lost");
        assert_eq!(detail.score, "9-13");
        assert_eq!(detail.map_id, "map-1");
        assert_eq!(detail.queue, "competitive");
        assert_eq!(detail.kd(), 2.0);

        let other = parse_match_details(&value, "p2").expect("player present");
        assert!(other.won);
        assert_eq!(other.score, "13-9");

        assert!(parse_match_details(&value, "absent").is_none());
        assert!(parse_match_details(&serde_json::json!({}), "p1").is_none());
    }

    #[test]
    fn aggregates_recent_stats_with_derived_ratios() {
        let value: Value = serde_json::from_str(DETAILS).unwrap();
        let one = parse_match_details(&value, "p1").unwrap();
        let stats = aggregate(&[one.clone(), one.clone()], 5);
        assert_eq!(stats.matches, 2);
        assert_eq!(stats.wins, 0);
        assert_eq!(stats.kills, 48);
        assert_eq!(stats.kd(), 2.0);
        assert_eq!(stats.win_rate(), 0.0);
        assert_eq!(stats.hs_pct(), 22.2);

        // `limit` caps how many matches feed the aggregate.
        assert_eq!(aggregate(&[one], 1).matches, 1);
        assert_eq!(aggregate(&[], 5).matches, 0);
    }

    #[test]
    fn empty_stats_render_without_dividing_by_zero() {
        let stats = RecentStats {
            matches: 3,
            wins: 1,
            kills: 0,
            deaths: 0,
            ..RecentStats::default()
        };
        assert_eq!(stats.kd(), 0.0);
        assert_eq!(stats.win_rate(), 33.3);
        assert_eq!(stats.hs_pct(), 0.0);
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
}
