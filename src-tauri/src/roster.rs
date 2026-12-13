//! Roster parsing for agent select (pregame) and live matches (core-game).
//!
//! Both payloads expose 10 players split over two teams. During agent select the
//! Riot IDs are *not* in the payload, so the engine resolves the missing ones
//! through `/name-service/v2/players` (one POST for up to 10 PUUIDs) and caches
//! the result by PUUID.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::util::{json_bool, json_i64, json_path, json_str};

/// Which side of the lobby a player is on.
///
/// Two-team modes report `Blue`/`Red`. Arena modes report `Team_1`…`Team_8` and
/// deathmatch reports nothing, which is why the raw label is kept: the overlay
/// only splits into two columns when the mode says it is team based.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Team {
    /// Attacking side first half.
    #[default]
    Blue,
    /// Defending side first half.
    Red,
    /// Anything that is not one of the two classic sides.
    Other,
}

impl Team {
    /// Parses Riot's `TeamID` strings, defaulting to Blue.
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some(value) if value.eq_ignore_ascii_case("red") => Self::Red,
            Some(value) if value.eq_ignore_ascii_case("blue") => Self::Blue,
            Some("") => Self::Blue,
            Some(_) => Self::Other,
            None => Self::Blue,
        }
    }
}

/// One player in the lobby.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RosterPlayer {
    /// Riot PUUID.
    pub puuid: String,
    /// Name part of the Riot ID (empty until resolved).
    pub name: String,
    /// Tag part of the Riot ID.
    pub tag: String,
    /// Team side.
    pub team: Team,
    /// True when the player is on the local player's team.
    pub ally: bool,
    /// Agent uuid.
    pub agent: String,
    /// Riot hides the name when this is set.
    pub incognito: bool,
    /// Account level reported by the roster, 0 when hidden.
    pub level: i64,
    /// Raw team label (`Red`, `Team_3`, empty in free-for-all modes).
    pub team_label: String,
    /// Party uuid: players queued together share it. Empty when not exposed.
    pub party_id: String,
}

impl RosterPlayer {
    /// `Name#TAG`, or an empty string when the name is still unknown.
    pub fn riot_id(&self) -> String {
        match (self.name.is_empty(), self.tag.is_empty()) {
            (true, _) => String::new(),
            (false, true) => self.name.clone(),
            (false, false) => format!("{}#{}", self.name, self.tag),
        }
    }
}

/// Parses `/pregame/v1/matches/{id}`.
pub fn parse_pregame(value: &Value, own_puuid: &str) -> Result<Vec<RosterPlayer>> {
    let teams = value
        .get("Teams")
        .and_then(Value::as_array)
        .ok_or(Error::Shape("/pregame/v1/matches"))?;
    let mut players = Vec::with_capacity(10);
    for team in teams {
        let team_id = json_str(team, "TeamID");
        let side = Team::parse(team_id.as_deref());
        let Some(list) = team.get("Players").and_then(Value::as_array) else {
            continue;
        };
        for entry in list {
            if let Some(player) = parse_entry(entry, side) {
                players.push(player);
            }
        }
    }
    Ok(finalize(players, own_puuid))
}

/// Parses `/core-game/v1/matches/{id}` (live match).
pub fn parse_coregame(value: &Value, own_puuid: &str) -> Result<Vec<RosterPlayer>> {
    let mut players = Vec::with_capacity(10);
    if let Some(list) = value.get("Players").and_then(Value::as_array) {
        for entry in list {
            let side = Team::parse(json_str(entry, "TeamID").as_deref());
            if let Some(player) = parse_entry(entry, side) {
                players.push(player);
            }
        }
    }
    // Older payloads only carry `Teams[].Players`.
    if players.is_empty() {
        if let Some(teams) = value.get("Teams").and_then(Value::as_array) {
            for team in teams {
                let side = Team::parse(json_str(team, "TeamID").as_deref());
                let Some(list) = team.get("Players").and_then(Value::as_array) else {
                    continue;
                };
                for entry in list {
                    if let Some(player) = parse_entry(entry, side) {
                        players.push(player);
                    }
                }
            }
        }
    }
    if players.is_empty() {
        return Err(Error::Shape("/core-game/v1/matches"));
    }
    Ok(finalize(players, own_puuid))
}

fn parse_entry(entry: &Value, team: Team) -> Option<RosterPlayer> {
    let puuid = json_str(entry, "Subject")
        .or_else(|| json_str(entry, "SubjectID"))
        .or_else(|| {
            json_path(entry, &["PlayerIdentity", "Subject"])
                .and_then(Value::as_str)
                .map(ToString::to_string)
        })?;
    let identity = entry.get("PlayerIdentity");
    let name = identity
        .and_then(|v| json_str(v, "GameName"))
        .or_else(|| json_str(entry, "GameName"))
        .unwrap_or_default();
    let tag = identity
        .and_then(|v| json_str(v, "TagLine"))
        .or_else(|| json_str(entry, "TagLine"))
        .unwrap_or_default();
    let incognito = identity.map(|v| json_bool(v, "Incognito")).unwrap_or(false);
    let level = identity
        .and_then(|v| json_i64(v, "AccountLevel"))
        .or_else(|| json_i64(entry, "AccountLevel"))
        .unwrap_or(0);
    let agent = json_str(entry, "CharacterID")
        .or_else(|| json_str(entry, "CharacterId"))
        .unwrap_or_default();
    let party_id = json_str(entry, "PartyID")
        .or_else(|| json_str(entry, "partyId"))
        .or_else(|| {
            json_path(entry, &["PlayerIdentity", "PartyID"])
                .and_then(Value::as_str)
                .map(ToString::to_string)
        })
        .unwrap_or_default();
    let team_label = json_str(entry, "TeamID")
        .or_else(|| json_str(entry, "teamId"))
        .unwrap_or_default();

    Some(RosterPlayer {
        puuid,
        // Pregame omits GameName/TagLine entirely; the empty names trigger one
        // name-service lookup for the whole lobby.
        name,
        tag,
        team,
        ally: false,
        agent,
        incognito,
        level,
        team_label,
        party_id,
    })
}

/// Marks allies/enemies and orders the list allies-first, then by name.
pub fn finalize(mut players: Vec<RosterPlayer>, own_puuid: &str) -> Vec<RosterPlayer> {
    let own_team = players
        .iter()
        .find(|player| !own_puuid.is_empty() && player.puuid == own_puuid)
        .map_or(Team::Blue, |player| player.team);
    // More than two labels means an arena/free-for-all payload: every player is
    // their own side, so nothing is an ally.
    let labels: std::collections::BTreeSet<&str> = players
        .iter()
        .map(|player| player.team_label.as_str())
        .filter(|label| !label.is_empty())
        .collect();
    let free_for_all = labels.len() > 2
        || players
            .iter()
            .any(|player| matches!(player.team, Team::Other));
    for player in &mut players {
        player.ally = if free_for_all {
            !own_puuid.is_empty() && player.puuid == own_puuid
        } else {
            player.team == own_team
        };
    }
    players.sort_by(|a, b| {
        b.ally
            .cmp(&a.ally)
            .then_with(|| a.team.cmp_key().cmp(&b.team.cmp_key()))
            .then_with(|| a.puuid.cmp(&b.puuid))
    });
    players
}

impl Team {
    /// Stable ordering key used only for sorting the roster.
    fn cmp_key(self) -> u8 {
        match self {
            Self::Blue => 0,
            Self::Red => 1,
            Self::Other => 2,
        }
    }
}

/// PUUIDs whose Riot ID still needs to be resolved.
pub fn missing_names(players: &[RosterPlayer]) -> Vec<String> {
    players
        .iter()
        .filter(|player| player.name.is_empty() && !player.incognito)
        .map(|player| player.puuid.clone())
        .collect()
}

/// Parses `/name-service/v2/players` into `puuid -> (name, tag)`.
pub fn parse_name_service(value: &Value) -> HashMap<String, (String, String)> {
    let mut names = HashMap::new();
    let entries = value
        .as_array()
        .cloned()
        .or_else(|| value.get("data").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    for entry in entries {
        let Some(puuid) = json_str(&entry, "Subject").or_else(|| json_str(&entry, "subject"))
        else {
            continue;
        };
        let name = json_str(&entry, "GameName")
            .or_else(|| json_str(&entry, "DisplayName"))
            .unwrap_or_default();
        // `DisplayName` sometimes carries "Name#TAG"; split it.
        let (name, tag) = match name.split_once('#') {
            Some((name, tag)) => (name.to_string(), tag.to_string()),
            None => (name, json_str(&entry, "TagLine").unwrap_or_default()),
        };
        let name = name.trim().to_string();
        if !name.is_empty() {
            names.insert(puuid, (name, tag.trim().to_string()));
        }
    }
    names
}

/// Merges resolved Riot IDs into the roster.
pub fn apply_names(players: &mut [RosterPlayer], names: &HashMap<String, (String, String)>) {
    for player in players.iter_mut() {
        if let Some((name, tag)) = names.get(&player.puuid) {
            if !name.is_empty() {
                player.name.clone_from(name);
                player.tag.clone_from(tag);
            }
        }
    }
}

/// Splits a roster into (allies, enemies) in display order.
pub fn split(players: &[RosterPlayer]) -> (Vec<RosterPlayer>, Vec<RosterPlayer>) {
    let (allies, enemies) = players
        .iter()
        .cloned()
        .partition::<Vec<_>, _>(|player| player.ally);
    (allies, enemies)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREGAME: &str = r#"{
      "ID": "match-1",
      "Teams": [
        {"TeamID": "Blue", "Players": [
          {"Subject": "own", "CharacterID": "jett", "PlayerIdentity": {"Subject": "own", "AccountLevel": 120, "Incognito": false}},
          {"Subject": "b2", "CharacterID": "sova", "PlayerIdentity": {"Subject": "b2", "AccountLevel": 40, "Incognito": false}},
          {"Subject": "b3", "CharacterID": "sage", "PlayerIdentity": {"Subject": "b3", "Incognito": true}}
        ]},
        {"TeamID": "Red", "Players": [
          {"Subject": "r1", "CharacterID": "omen", "PlayerIdentity": {"Subject": "r1", "AccountLevel": 300}},
          {"Subject": "r2", "CharacterID": "cypher", "PlayerIdentity": {"Subject": "r2", "Incognito": true}}
        ]}
      ]
    }"#;

    const COREGAME: &str = r#"{
      "MatchID": "match-2",
      "Players": [
        {"Subject": "own", "TeamID": "Red", "CharacterID": "raze", "PlayerIdentity": {"GameName": "Me", "TagLine": "EUW", "AccountLevel": 120}},
        {"Subject": "r2", "TeamID": "Red", "CharacterID": "viper", "PlayerIdentity": {"GameName": "Ally", "TagLine": "EUW", "AccountLevel": 55}},
        {"Subject": "b1", "TeamID": "Blue", "CharacterID": "reyna", "PlayerIdentity": {"GameName": "Enemy", "TagLine": "NA1", "AccountLevel": 88}}
      ]
    }"#;

    #[test]
    fn pregame_roster_is_split_by_team_and_marked() {
        let value: Value = serde_json::from_str(PREGAME).unwrap();
        let players = parse_pregame(&value, "own").unwrap();
        assert_eq!(players.len(), 5);
        let allies: Vec<_> = players.iter().filter(|p| p.ally).collect();
        assert_eq!(allies.len(), 3);
        assert_eq!(players[0].team, Team::Blue);
        assert!(players[0].ally);
        // Enemies come last after sorting.
        assert!(!players[players.len() - 1].ally);
        let own = players.iter().find(|p| p.puuid == "own").unwrap();
        assert_eq!(own.level, 120);
        assert_eq!(own.agent, "jett");
    }

    #[test]
    fn pregame_names_are_empty_and_requested() {
        let value: Value = serde_json::from_str(PREGAME).unwrap();
        let players = parse_pregame(&value, "own").unwrap();
        let missing = missing_names(&players);
        assert_eq!(missing.len(), 3, "only non-incognito players are looked up");
    }

    #[test]
    fn coregame_uses_names_from_the_payload() {
        let value: Value = serde_json::from_str(COREGAME).unwrap();
        let players = parse_coregame(&value, "own").unwrap();
        assert_eq!(players.len(), 3);
        let ally = players.iter().find(|p| p.puuid == "r2").unwrap();
        assert!(ally.ally, "same team as own");
        assert_eq!(ally.riot_id(), "Ally#EUW");
        let enemy = players.iter().find(|p| p.puuid == "b1").unwrap();
        assert!(!enemy.ally);
        assert_eq!(enemy.name, "Enemy");
        assert!(missing_names(&players).is_empty());
    }

    #[test]
    fn missing_own_puuid_defaults_allies_to_blue() {
        let value: Value = serde_json::from_str(COREGAME).unwrap();
        let players = parse_coregame(&value, "not-in-lobby").unwrap();
        let blue = players.iter().filter(|p| p.ally).count();
        assert_eq!(blue, 1);
    }

    #[test]
    fn name_service_response_merges_into_roster() {
        let value: Value = serde_json::from_str(
            r#"[{"Subject":"b2","GameName":"SovaMain","TagLine":"EUW"},
                {"Subject":"b3","DisplayName":"Hidden#TAG"},
                {"Subject":"","GameName":"Junk"}]"#,
        )
        .unwrap();
        let names = parse_name_service(&value);
        assert_eq!(names.len(), 2);
        assert_eq!(names["b2"], ("SovaMain".to_string(), "EUW".to_string()));
        assert_eq!(names["b3"], ("Hidden".to_string(), "TAG".to_string()));

        let roster: Value = serde_json::from_str(PREGAME).unwrap();
        let mut players = parse_pregame(&roster, "own").unwrap();
        apply_names(&mut players, &names);
        let resolved = players.iter().find(|p| p.puuid == "b2").unwrap();
        assert_eq!(resolved.riot_id(), "SovaMain#EUW");
    }

    #[test]
    fn malformed_rosters_error_instead_of_panicking() {
        let value: Value = serde_json::from_str(r#"{"Teams":[]}"#).unwrap();
        assert!(parse_pregame(&value, "own").is_ok());
        let value: Value = serde_json::from_str(r#"{}"#).unwrap();
        assert!(parse_pregame(&value, "own").is_err());
        assert!(parse_coregame(&value, "own").is_err());
    }

    #[test]
    fn split_keeps_allies_first() {
        let value: Value = serde_json::from_str(PREGAME).unwrap();
        let players = parse_pregame(&value, "own").unwrap();
        let (allies, enemies) = split(&players);
        assert_eq!(allies.len(), 3);
        assert_eq!(enemies.len(), 2);
        assert!(allies.iter().all(|p| p.ally));
        assert!(enemies.iter().all(|p| !p.ally));
    }
}
