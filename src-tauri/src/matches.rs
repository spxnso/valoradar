//! Full match pages: every player of both teams, plus the on-disk match store.
//!
//! A match is immutable once it has finished, so its parsed page is written to
//! `data_dir/matches/{match_id}.json` the first time it is read and served from
//! there afterwards. The profile refresh reads the same store, which is what
//! makes match history incremental: a match already on disk costs no request.
//!
//! The stored record is deliberately small (a few kB): the raw payload is ~1 MB
//! because it carries every round, every kill and every damage hit, and none of
//! that is needed once the page and the weapon tally are built.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::assets::Assets;
use crate::gamedata;
use crate::http::RiotAuth;
use crate::modes;
use crate::shared::{read, Shared};
use crate::stats::{self, MatchDetail};
use crate::util::{
    json_i64, json_path, json_str, read_json_file, round_one, unix_now, write_json_file,
};

/// One row of the match page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MatchPlayer {
    /// PUUID.
    pub puuid: String,
    /// Riot ID name; empty when Riot hid it.
    pub name: String,
    /// Riot ID tag.
    pub tag: String,
    /// True when the payload carried no Riot ID for this player.
    pub incognito: bool,
    /// Agent uuid.
    pub agent_id: String,
    /// Agent display name.
    pub agent: String,
    /// Agent portrait.
    pub agent_icon: String,
    /// Player card uuid (resolved by the frontend against `GameData`).
    pub card: String,
    /// Tier at the time of the match (0 = unranked that act).
    pub rank_tier: i64,
    /// Rank name for `rank_tier`.
    pub rank_name: String,
    /// Badge URL for `rank_tier`.
    pub rank_icon: String,
    /// Badge accent colour.
    pub rank_color: String,
    /// Account level, `None` when hidden.
    pub level: Option<i64>,
    /// Kills.
    pub kills: u32,
    /// Deaths.
    pub deaths: u32,
    /// Assists.
    pub assists: u32,
    /// K/D for this match.
    pub kd: f64,
    /// Headshot share, `None` without shot data.
    pub hs_pct: Option<f64>,
    /// Average combat score, `None` when the payload has no round count.
    pub acs: Option<u32>,
    /// Damage dealt, `None` when the payload has no round damage table.
    pub damage: Option<u32>,
    /// True for the local player.
    pub is_self: bool,
}

/// One team column of the match page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MatchTeam {
    /// Riot team id, e.g. `Blue` or `Team_6`.
    pub team_id: String,
    /// `your team` / `enemy team` / `team 6`.
    pub title: String,
    /// True when this team won.
    pub won: bool,
    /// Rounds won.
    pub rounds: u32,
    /// True for the local player's team.
    pub ally: bool,
    /// Players, best score first.
    pub players: Vec<MatchPlayer>,
}

/// Everything the match page renders.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MatchView {
    /// Match id.
    pub match_id: String,
    /// Raw map id.
    pub map_id: String,
    /// Map name.
    pub map: String,
    /// Map splash URL.
    pub splash: String,
    /// Queue id.
    pub queue: String,
    /// Mode display name.
    pub mode: String,
    /// Match start, unix seconds.
    pub started_at: i64,
    /// `win` / `loss` / `none`.
    pub outcome: String,
    /// `13-9`, or the arena round count.
    pub score: String,
    /// True when the match was ranked.
    pub ranked: bool,
    /// Teams, the local player's team first.
    pub teams: Vec<MatchTeam>,
    /// Unix seconds of the fetch.
    pub fetched_at: i64,
}

impl MatchView {
    /// Total players across every team.
    pub fn player_count(&self) -> usize {
        self.teams.iter().map(|team| team.players.len()).sum()
    }
}

/// A stored match: the page plus the pieces the profile aggregates need.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MatchRecord {
    /// The page.
    pub view: MatchView,
    /// The local player's row, when they were in this match.
    pub self_row: Option<MatchDetail>,
    /// Kills per weapon uuid, for the local player.
    pub weapons: BTreeMap<String, u32>,
}

/// Directory the per-match records live in.
pub fn store_dir(shared: &Shared) -> PathBuf {
    shared.data_dir.join("matches")
}

/// Path of one match record.
pub fn record_path(dir: &std::path::Path, match_id: &str) -> PathBuf {
    let safe: String = match_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    dir.join(format!("{safe}.json"))
}

/// Reads a stored record, if one exists.
pub fn read_record(dir: &std::path::Path, match_id: &str) -> Option<MatchRecord> {
    if match_id.is_empty() {
        return None;
    }
    read_json_file(&record_path(dir, match_id))
}

/// Writes a record. Failures are logged, never fatal: the page still renders.
pub fn write_record(dir: &std::path::Path, record: &MatchRecord) {
    let path = record_path(dir, &record.view.match_id);
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    if let Err(err) = write_json_file(&path, record) {
        eprintln!("valoradar: match cache write failed: {err}");
    }
}

/// Builds the page from a `pd /match-details/v1/matches/{id}` payload.
///
/// Pure, so the whole layout is unit-tested against captured payloads.
pub fn parse_view(value: &Value, assets: &Assets, self_puuid: &str) -> MatchView {
    let players = value
        .get("players")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let match_id = json_path(value, &["matchInfo", "matchId"])
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let map_id = json_path(value, &["matchInfo", "mapId"])
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let map = assets.map_asset(&map_id);
    let mode = modes::detect(value);
    let started_at = json_path(value, &["matchInfo", "gameStartMillis"])
        .and_then(Value::as_i64)
        .map(|ms| ms / 1000)
        .unwrap_or_default();

    // Shots and damage are summed per subject from the round table; the page
    // shows a dash for a player the payload has no round data for (arena modes
    // ship an empty damage table).
    let mut shots: HashMap<String, (u32, u32, u32)> = HashMap::new();
    let mut rounds_with_shots: HashMap<String, u32> = HashMap::new();
    if let Some(rounds) = value.get("roundResults").and_then(Value::as_array) {
        for round in rounds {
            let Some(stats) = round.get("playerStats").and_then(Value::as_array) else {
                continue;
            };
            for entry in stats {
                let Some(subject) = json_str(entry, "subject") else {
                    continue;
                };
                let Some(damage) = entry.get("damage").and_then(Value::as_array) else {
                    continue;
                };
                let slot = shots.entry(subject.clone()).or_default();
                let mut counted = false;
                for hit in damage {
                    let head = json_i64(hit, "headshots").unwrap_or_default().max(0);
                    let body = json_i64(hit, "bodyshots").unwrap_or_default().max(0);
                    let leg = json_i64(hit, "legshots").unwrap_or_default().max(0);
                    counted |= head + body + leg > 0;
                    slot.0 += u32::try_from(head).unwrap_or_default();
                    slot.1 += u32::try_from(body).unwrap_or_default();
                    slot.2 += u32::try_from(leg).unwrap_or_default();
                }
                if counted {
                    *rounds_with_shots.entry(subject).or_default() += 1;
                }
            }
        }
    }

    let own_team = players
        .iter()
        .find(|player| json_str(player, "subject").as_deref() == Some(self_puuid))
        .and_then(|player| json_str(player, "teamId"))
        .unwrap_or_default();

    // Team results: a normal match has two, an arena eight. `won` is the only
    // reliable flag, and `roundsWon` the only score.
    let teams_raw = value
        .get("teams")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut team_meta: BTreeMap<String, (bool, u32)> = BTreeMap::new();
    for team in &teams_raw {
        let Some(id) = json_str(team, "teamId") else {
            continue;
        };
        let won = team.get("won").and_then(Value::as_bool).unwrap_or(false);
        let rounds = json_i64(team, "roundsWon")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or_default();
        team_meta.insert(id, (won, rounds));
    }

    let rows: Vec<MatchPlayer> = players
        .iter()
        .filter(|player| {
            // Observers and coaches are not on the scoreboard.
            !player
                .get("isObserver")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .map(|player| {
            let puuid = json_str(player, "subject").unwrap_or_default();
            let level = json_i64(player, "accountLevel").filter(|level| *level > 0);
            let round_stats = player.get("stats");
            let number = |field: &str| -> u32 {
                round_stats
                    .and_then(|stats| json_i64(stats, field))
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or_default()
            };
            let kills = number("kills");
            let deaths = number("deaths");
            let combat_score = number("score");
            let rounds_played = number("roundsPlayed");
            let (head, body, leg) = shots.get(&puuid).copied().unwrap_or_default();
            let hs_pct = if rounds_with_shots.get(&puuid).copied().unwrap_or_default() > 0 {
                let total = head + body + leg;
                (total > 0).then(|| round_one(f64::from(head) * 100.0 / f64::from(total)))
            } else {
                None
            };
            let damage: u32 = player
                .get("roundDamage")
                .and_then(Value::as_array)
                .map(|hits| {
                    hits.iter()
                        .filter_map(|hit| json_i64(hit, "damage"))
                        .filter(|damage| *damage > 0)
                        .sum::<i64>()
                        .max(0) as u32
                })
                .unwrap_or_default();
            let tier = json_i64(player, "competitiveTier").unwrap_or_default();
            let rank = assets.tier(tier);
            let agent =
                gamedata::agent(assets, &json_str(player, "characterId").unwrap_or_default());
            let name = json_str(player, "gameName").unwrap_or_default();
            let tag = json_str(player, "tagLine").unwrap_or_default();
            MatchPlayer {
                incognito: name.trim().is_empty(),
                name: name.trim().to_string(),
                tag: tag.trim().to_string(),
                agent_id: agent.uuid,
                agent: agent.name,
                agent_icon: agent.icon,
                card: json_str(player, "playerCard").unwrap_or_default(),
                rank_tier: tier,
                rank_name: if tier > 0 { rank.name } else { String::new() },
                rank_icon: if tier > 0 { rank.icon } else { String::new() },
                rank_color: rank.color,
                level,
                kills,
                deaths,
                assists: number("assists"),
                kd: if deaths == 0 {
                    f64::from(kills)
                } else {
                    round_one(f64::from(kills) / f64::from(deaths))
                },
                hs_pct,
                acs: (rounds_played > 0).then(|| combat_score / rounds_played),
                damage: (damage > 0).then_some(damage),
                is_self: !self_puuid.is_empty() && puuid == self_puuid,
                puuid,
            }
        })
        .collect();

    // Team grouping, keeping the payload's team ids.
    let mut grouped: Vec<MatchTeam> = Vec::new();
    let team_of: HashMap<String, String> = players
        .iter()
        .filter_map(|player| {
            let puuid = json_str(player, "subject")?;
            let team = json_str(player, "teamId")?;
            Some((puuid, team))
        })
        .collect();
    let mut team_ids: Vec<String> = Vec::new();
    for row in &rows {
        if let Some(team) = team_of.get(&row.puuid) {
            if !team_ids.contains(team) {
                team_ids.push(team.clone());
            }
        }
    }
    for team_id in team_ids {
        let mut players_in_team: Vec<MatchPlayer> = rows
            .iter()
            .filter(|row| team_of.get(&row.puuid).is_some_and(|team| *team == team_id))
            .cloned()
            .collect();
        players_in_team.sort_by(|a, b| {
            b.acs
                .unwrap_or_default()
                .cmp(&a.acs.unwrap_or_default())
                .then_with(|| b.kills.cmp(&a.kills))
                .then_with(|| a.name.cmp(&b.name))
        });
        let (won, rounds) = team_meta.get(&team_id).copied().unwrap_or_default();
        let ally = !own_team.is_empty() && team_id == own_team;
        // "your team / enemy team" only for a round-based two-team mode; an
        // arena fields up to eight pairs and reads better as `team 6`.
        let title = if team_meta.len() == 2 && mode.team_based {
            if ally {
                "your team".to_string()
            } else {
                "enemy team".to_string()
            }
        } else if ally {
            "your team".to_string()
        } else {
            team_label(&team_id)
        };
        grouped.push(MatchTeam {
            team_id,
            title,
            won,
            rounds,
            ally,
            players: players_in_team,
        });
    }
    // Own team first, then the winner, then by round count.
    grouped.sort_by(|a, b| {
        b.ally
            .cmp(&a.ally)
            .then_with(|| b.won.cmp(&a.won))
            .then_with(|| b.rounds.cmp(&a.rounds))
            .then_with(|| a.team_id.cmp(&b.team_id))
    });

    let outcome = if grouped.iter().any(|team| team.ally && team.won) {
        "win"
    } else if grouped.iter().any(|team| team.ally) && grouped.iter().any(|team| team.won) {
        "loss"
    } else {
        "none"
    };
    let own_rounds = grouped
        .iter()
        .find(|team| team.ally)
        .map(|team| team.rounds)
        .unwrap_or_default();
    let opponent_rounds = grouped
        .iter()
        .filter(|team| !team.ally)
        .map(|team| team.rounds)
        .max()
        .unwrap_or_default();
    let score = if grouped.len() == 2 && outcome != "none" {
        format!("{own_rounds}-{opponent_rounds}")
    } else if own_rounds > 0 {
        own_rounds.to_string()
    } else {
        String::new()
    };

    MatchView {
        match_id,
        map_id: map_id.clone(),
        map: map.map_or_else(|| assets.map(&map_id), |map| map.name.clone()),
        splash: map.map(|map| map.splash.clone()).unwrap_or_default(),
        queue: modes::queue_of(value),
        mode: mode.name,
        started_at,
        outcome: outcome.to_string(),
        score,
        ranked: mode.ranked,
        teams: grouped,
        fetched_at: unix_now(),
    }
}

/// `Team_6` -> `team 6`; `Blue` -> `blue team`.
fn team_label(team_id: &str) -> String {
    let lower = team_id.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("team_") {
        return format!("team {rest}");
    }
    if lower == "blue" || lower == "red" {
        return format!("{lower} team");
    }
    lower
}

/// Kills per weapon uuid for one player, from the payload's kill list.
///
/// Both shapes Riot ships are read: a top-level `kills` array (arena modes) and
/// the per-round `kills` inside `roundResults` (standard modes). Only weapon
/// finishes count, so ability and fall damage do not pollute the tally.
pub fn weapon_kills(value: &Value, puuid: &str) -> BTreeMap<String, u32> {
    let mut out: BTreeMap<String, u32> = BTreeMap::new();
    let mut tally = |kill: &Value| {
        if json_str(kill, "killer").as_deref() != Some(puuid) {
            return;
        }
        let damage = kill.get("finishingDamage");
        let kind = damage
            .and_then(|damage| json_str(damage, "damageType"))
            .unwrap_or_default();
        if !kind.eq_ignore_ascii_case("weapon") {
            return;
        }
        let Some(item) = damage.and_then(|damage| json_str(damage, "damageItem")) else {
            return;
        };
        if item.is_empty() {
            return;
        }
        let key = gamedata::key(&item);
        *out.entry(key).or_default() += 1;
    };
    if let Some(kills) = value.get("kills").and_then(Value::as_array) {
        for kill in kills {
            tally(kill);
        }
    }
    if let Some(rounds) = value.get("roundResults").and_then(Value::as_array) {
        for round in rounds {
            let Some(stats) = round.get("playerStats").and_then(Value::as_array) else {
                continue;
            };
            for entry in stats {
                let Some(kills) = entry.get("kills").and_then(Value::as_array) else {
                    continue;
                };
                for kill in kills {
                    tally(kill);
                }
            }
        }
    }
    out
}

/// Builds a record from a payload.
pub fn parse_record(value: &Value, assets: &Assets, self_puuid: &str) -> MatchRecord {
    MatchRecord {
        view: parse_view(value, assets, self_puuid),
        self_row: if self_puuid.is_empty() {
            None
        } else {
            stats::parse_match_details(value, self_puuid)
        },
        weapons: if self_puuid.is_empty() {
            BTreeMap::new()
        } else {
            weapon_kills(value, self_puuid)
        },
    }
}

/// Loads a match page, cache first.
///
/// A miss fetches `/match-details` once, resolves any missing Riot ID through
/// the name service (one extra POST for the whole lobby) and stores the record.
pub async fn load(shared: &Arc<Shared>, match_id: &str) -> Result<MatchRecord, String> {
    if match_id.is_empty() {
        return Err("no-match".to_string());
    }
    let dir = store_dir(shared);
    if let Some(record) = read_record(&dir, match_id) {
        return Ok(record);
    }
    if shared.mode == "mock" {
        return crate::mock::match_record(shared, match_id);
    }

    let (access, entitlements) = {
        let auth = read(&shared.auth);
        (
            auth.tokens().access.clone(),
            auth.tokens().entitlements.clone(),
        )
    };
    if access.is_empty() || entitlements.is_empty() {
        return Err("no-session".to_string());
    }
    let auth = RiotAuth::new(&access, &entitlements, &shared.client_version())
        .map_err(|err| err.kind().to_string())?;
    let region = shared.region();
    let value: Value = shared
        .http
        .pd_get(
            &region,
            &crate::endpoints::path::match_details(match_id),
            &auth,
        )
        .await
        .map_err(|err| err.kind().to_string())?;

    let self_puuid = read(&shared.auth)
        .session()
        .map(|session| session.puuid.clone())
        .unwrap_or_default();
    let assets = shared.assets();
    let mut record = parse_record(&value, &assets, &self_puuid);

    if record
        .view
        .teams
        .iter()
        .flat_map(|team| team.players.iter())
        .any(|player| player.name.is_empty())
    {
        let missing: Vec<String> = record
            .view
            .teams
            .iter()
            .flat_map(|team| team.players.iter())
            .filter(|player| player.name.is_empty() && !player.puuid.is_empty())
            .map(|player| player.puuid.clone())
            .collect();
        if !missing.is_empty() {
            if let Ok(value) = shared
                .http
                .pd_post::<_, Value>(
                    &region,
                    crate::endpoints::path::NAME_SERVICE,
                    &auth,
                    &missing,
                )
                .await
            {
                let names = crate::roster::parse_name_service(&value);
                for team in &mut record.view.teams {
                    for player in &mut team.players {
                        if let Some((name, tag)) = names.get(&player.puuid) {
                            player.name = name.clone();
                            player.tag = tag.clone();
                            player.incognito = false;
                        }
                    }
                }
            }
        }
    }

    write_record(&dir, &record);
    Ok(record)
}

/// Loads several matches, reusing whatever the store already has.
///
/// Every id costs at most one request, and a stored match costs none, which is
/// what makes the profile history incremental across launches.
pub async fn load_many(shared: &Arc<Shared>, ids: &[String]) -> Vec<MatchRecord> {
    let dir = store_dir(shared);
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(record) = read_record(&dir, id) {
            out.push(record);
            continue;
        }
        match load(shared, id).await {
            Ok(record) => out.push(record),
            Err(err) => {
                if err == "no-session" {
                    // The session is gone; the remaining ids would fail alike.
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const AGENTS: &str = r#"{"data":[
      {"uuid":"add6443a-41bd-e414-f6ad-e58d267f4e95","displayName":"Jett","displayIconSmall":"jett.png"},
      {"uuid":"773f0c78-4486-752b-68ef-4585d7f4b848","displayName":"KAY/O","displayIconSmall":"kayo.png"}
    ]}"#;
    const MAPS: &str = r#"{"data":[
      {"uuid":"7eaecc1b-4337-bbf6-6ab9-04b8f06b3319","displayName":"Ascent",
       "mapUrl":"/Game/Maps/Ascent/Ascent","splash":"ascent.png"}
    ]}"#;
    const TIERS: &str = r#"{"data":[{"uuid":"x","tiers":[
      {"tier":0,"tierName":"UNRANKED","color":"5a5a5a"},
      {"tier":9,"tierName":"SILVER 3","color":"8a6a3d","largeIcon":"silver.png"},
      {"tier":17,"tierName":"PLATINUM 3","color":"3fb0c4","largeIcon":"plat.png"}
    ]}]}"#;

    fn assets() -> Assets {
        Assets {
            agents: crate::assets::parse_agents(&serde_json::from_str(AGENTS).unwrap()),
            maps: crate::assets::parse_maps(&serde_json::from_str(MAPS).unwrap()),
            tiers: crate::assets::parse_tiers(&serde_json::from_str(TIERS).unwrap()),
            ..Assets::default()
        }
    }

    /// Trimmed but faithful competitive payload: two teams, two players each,
    /// one round of damage data and one round of kills.
    fn payload() -> Value {
        json!({
            "matchInfo": {
                "matchId": "m-1", "mapId": "/Game/Maps/Ascent/Ascent",
                "queueID": "competitive", "isRanked": true,
                "gameStartMillis": 1_700_000_000_000i64
            },
            "players": [
                {"subject":"me","gameName":"Kinda","tagLine":"0067","teamId":"Blue",
                 "characterId":"add6443a-41bd-e414-f6ad-e58d267f4e95","playerCard":"card-1",
                 "accountLevel":92,"competitiveTier":9,
                 "stats":{"score":400,"roundsPlayed":20,"kills":20,"deaths":10,"assists":3},
                 "roundDamage":[{"round":1,"damage":150},{"round":2,"damage":50}]},
                {"subject":"mate","gameName":"","tagLine":"","teamId":"Blue",
                 "characterId":"773f0c78-4486-752b-68ef-4585d7f4b848","playerCard":"card-2",
                 "accountLevel":40,"competitiveTier":17,
                 "stats":{"score":200,"roundsPlayed":20,"kills":5,"deaths":15,"assists":1}},
                {"subject":"foe","gameName":"Enemy","tagLine":"EUW","teamId":"Red",
                 "characterId":"add6443a-41bd-e414-f6ad-e58d267f4e95","playerCard":"card-3",
                 "accountLevel":120,"competitiveTier":0,
                 "stats":{"score":300,"roundsPlayed":20,"kills":15,"deaths":12,"assists":0}},
                {"subject":"observer","gameName":"Spec","tagLine":"X","teamId":"",
                 "isObserver":true,"competitiveTier":0,
                 "stats":{"score":0,"roundsPlayed":0,"kills":0,"deaths":0,"assists":0}}
            ],
            "teams": [
                {"teamId":"Blue","won":true,"roundsWon":13},
                {"teamId":"Red","won":false,"roundsWon":9}
            ],
            "roundResults": [
                {"playerStats":[
                    {"subject":"me","damage":[{"receiver":"foe","damage":150,"headshots":2,"bodyshots":1,"legshots":0}],
                     "kills":[{"killer":"me","victim":"foe","finishingDamage":{"damageType":"Weapon","damageItem":"9C82E19D-4575-0200-1A81-3EACF00CF872"}}]},
                    {"subject":"foe","damage":[{"receiver":"me","damage":100,"headshots":0,"bodyshots":4,"legshots":0}]}
                ]}
            ]
        })
    }

    #[test]
    fn builds_both_team_columns_with_names_ranks_and_stats() {
        let view = parse_view(&payload(), &assets(), "me");
        assert_eq!(view.map, "Ascent");
        assert_eq!(view.splash, "ascent.png");
        assert_eq!(view.mode, "Competitive");
        assert_eq!(view.outcome, "win");
        assert_eq!(view.score, "13-9");
        assert_eq!(
            view.player_count(),
            3,
            "observers are not on the scoreboard"
        );

        // Own team first, and the enemy column keeps the payload's team id.
        let ally = &view.teams[0];
        assert!(ally.ally);
        assert_eq!(ally.title, "your team");
        assert_eq!(ally.players.len(), 2);
        assert_eq!(view.teams[1].title, "enemy team");

        let me = &ally.players[0];
        assert_eq!(me.name, "Kinda");
        assert_eq!(me.agent, "Jett");
        assert_eq!(me.rank_name, "Silver 3");
        assert_eq!(me.rank_icon, "silver.png");
        assert_eq!(me.damage, Some(200));
        assert_eq!(me.acs, Some(20), "400 combat score over 20 rounds");
        assert_eq!(me.hs_pct, Some(round_one(200.0 / 3.0)));
        assert!(me.is_self);

        let mate = &ally.players[1];
        assert!(mate.incognito, "an empty gameName is flagged for the UI");
        assert_eq!(mate.rank_name, "Platinum 3");
        assert_eq!(mate.hs_pct, None, "no damage rows means a dash, not 0 %");
        assert_eq!(mate.damage, None);

        let foe = &view.teams[1].players[0];
        assert_eq!(foe.rank_tier, 0);
        assert!(
            foe.rank_name.is_empty(),
            "an unranked player keeps a dash badge"
        );
    }

    #[test]
    fn arena_payload_keeps_every_team_and_its_round_count() {
        let value = json!({
            "matchInfo": {"matchId":"arena","mapId":"/Game/Maps/Ascent/Ascent",
                          "queueID":"abilitydraftarena","isRanked":false},
            "players": [
                {"subject":"me","teamId":"Team_6","characterId":"773f0c78-4486-752b-68ef-4585d7f4b848",
                 "competitiveTier":0,"stats":{"kills":3,"deaths":2,"assists":0,"score":300,"roundsPlayed":6}},
                {"subject":"p2","gameName":"Other","tagLine":"NA1","teamId":"Team_1","competitiveTier":0,
                 "stats":{"kills":1,"deaths":3,"assists":0,"score":100,"roundsPlayed":6}}
            ],
            "teams": [
                {"teamId":"Team_1","won":true,"roundsWon":12},
                {"teamId":"Team_6","won":false,"roundsWon":4}
            ]
        });
        let view = parse_view(&value, &assets(), "me");
        assert_eq!(view.teams.len(), 2);
        assert_eq!(view.outcome, "loss");
        assert_eq!(view.score, "4-12");
        assert_eq!(view.teams[0].title, "your team");
        assert_eq!(view.teams[1].title, "team 1");
    }

    #[test]
    fn weapon_kills_count_only_weapon_finishes() {
        let value = payload();
        let tally = weapon_kills(&value, "me");
        // The payload's item is upper case; the store keeps it normalised so it
        // matches the asset table's lower-case uuid.
        assert_eq!(
            tally.get("9c82e19d-4575-0200-1a81-3eacf00cf872").copied(),
            Some(1)
        );
        assert_eq!(tally.len(), 1);
        assert!(weapon_kills(&value, "someone-else").is_empty());
    }

    #[test]
    fn a_record_round_trips_through_serde() {
        let record = parse_record(&payload(), &assets(), "me");
        let text = serde_json::to_string(&record).expect("serialises");
        let back: MatchRecord = serde_json::from_str(&text).expect("deserialises");
        assert_eq!(back, record);
        assert!(back.self_row.is_some());
        assert_eq!(back.weapons.len(), 1);
    }

    #[test]
    fn record_paths_reject_traversal() {
        let dir = std::path::Path::new("C:/tmp/matches");
        let path = record_path(dir, "../../evil/../id");
        // Separators and dots are stripped, so the result is one file inside the
        // store directory rather than a path that escapes it.
        assert_eq!(path.parent(), Some(dir));
        assert!(!path.to_string_lossy().contains(".."));
    }
}
