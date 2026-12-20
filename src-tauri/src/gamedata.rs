//! The one place that turns a Riot id into a name.
//!
//! Riot does not send ids in a single shape. The same field can carry
//! * a uuid — `add6443a-41bd-e414-f6ad-e58d267f4e95`
//! * a blueprint path — `/Game/Maps/Jam/Jam`
//! * a bare asset name — `Jam`
//!
//! Both the overlay and the dashboard resolve through this module (Rust) and
//! through `src/lib/gamedata.ts` (frontend, same normalisation), so nothing ever
//! renders `unknown` while valorant-api.com has the mapping.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::assets::{Agent, Assets, MapAsset, Tier};
use crate::modes::{self, ModeInfo};

/// Normalises any identifier Riot hands us into a lookup key.
///
/// * `/Game/Maps/Jam/Jam` -> `jam`
/// * `/Game/Maps/Jam/Jam.Jam_C` -> `jam`
/// * `ADD6443A-41BD-E414-F6AD-E58D267F4E95` -> the same uuid, lowercased
/// * `  Jam  ` -> `jam`
pub fn key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let tail = trimmed.rsplit_once('/').map_or(trimmed, |(_, tail)| tail);
    let tail = tail.split('.').next().unwrap_or(tail);
    tail.to_ascii_lowercase()
}

/// Resolves an agent from a uuid, an asset path or a display name.
pub fn agent(assets: &Assets, raw: &str) -> Agent {
    let alias = key(raw);
    if alias.is_empty() {
        return Agent::default();
    }
    let uuid = assets_key(assets, &alias);
    if let Some(found) = assets.agents.get(uuid.as_str()) {
        return found.clone();
    }
    if let Some(found) = assets
        .agents
        .values()
        .find(|agent| key(agent.name.as_str()) == alias)
    {
        return found.clone();
    }
    Agent {
        uuid: raw.to_string(),
        name: String::new(),
        icon: String::new(),
    }
}

/// `assets.agents` is keyed by uuid; this returns the uuid whose normalised key
/// matches, so an upper-cased uuid still resolves.
fn assets_key(assets: &Assets, alias: &str) -> String {
    if assets.agents.contains_key(alias) {
        return alias.to_string();
    }
    assets
        .agents
        .keys()
        .find(|uuid| uuid.eq_ignore_ascii_case(alias))
        .cloned()
        .unwrap_or_else(|| alias.to_string())
}

/// Resolves the map for a uuid, a blueprint path or a display name.
pub fn map<'a>(assets: &'a Assets, raw: &str) -> Option<&'a MapAsset> {
    let alias = key(raw);
    if alias.is_empty() {
        return None;
    }
    if let Some(found) = assets
        .maps
        .values()
        .find(|map| map.key.eq_ignore_ascii_case(&alias))
    {
        return Some(found);
    }
    if let Some(found) = assets.maps.get(&alias) {
        return Some(found);
    }
    assets
        .maps
        .values()
        .find(|map| map.name.eq_ignore_ascii_case(&alias))
}

/// Map display name, empty when genuinely unknown.
pub fn map_name(assets: &Assets, raw: &str) -> String {
    map(assets, raw)
        .map(|map| map.name.clone())
        .unwrap_or_default()
}

/// Resolves a player card uuid. Card ids are plain uuids in the payload
/// (sometimes upper-cased), so the lookup is case-insensitive.
pub fn card(assets: &Assets, raw: &str) -> crate::assets::Card {
    let alias = key(raw);
    if alias.is_empty() {
        return crate::assets::Card::default();
    }
    if let Some(found) = assets.cards.get(&alias) {
        return found.clone();
    }
    assets
        .cards
        .values()
        .find(|card| card.uuid.eq_ignore_ascii_case(&alias))
        .cloned()
        .unwrap_or_default()
}

/// Resolves a weapon uuid, as carried by `finishingDamage.damageItem`.
pub fn weapon(assets: &Assets, raw: &str) -> crate::assets::Weapon {
    let alias = key(raw);
    if alias.is_empty() {
        return crate::assets::Weapon::default();
    }
    if let Some(found) = assets.weapons.get(&alias) {
        return found.clone();
    }
    assets
        .weapons
        .values()
        .find(|weapon| weapon.uuid.eq_ignore_ascii_case(&alias))
        .cloned()
        .unwrap_or_default()
}

/// Tier view through the same module so every surface formats ranks alike.
pub fn tier(assets: &Assets, tier: i64) -> Tier {
    assets.tier(tier)
}

/// Static data handed to the frontend once, already normalised.
///
/// The keys combine every alias Riot uses (uuid, lowercased uuid, blueprint
/// path, lowercased display name), so the frontend resolves with one map lookup
/// instead of re-implementing the rules.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GameData {
    /// Agent name and portrait by any alias.
    pub agents: BTreeMap<String, Agent>,
    /// Map name and splash by any alias.
    pub maps: BTreeMap<String, MapRef>,
    /// Weapon name and kill icon by uuid (and lowercased name).
    pub weapons: BTreeMap<String, WeaponRef>,
    /// Tier ladder.
    pub tiers: Vec<Tier>,
    /// Mode registry, for labels and column sets.
    pub modes: Vec<ModeInfo>,
}

/// The subset of a weapon the UI draws.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WeaponRef {
    /// Display name.
    pub name: String,
    /// Kill-feed icon URL.
    pub icon: String,
}

/// The subset of a map the UI draws.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MapRef {
    /// Display name.
    pub name: String,
    /// Splash image URL.
    pub splash: String,
}

/// Builds the frontend payload from the asset cache.
pub fn game_data(assets: &Assets) -> GameData {
    let mut agents = BTreeMap::new();
    for (uuid, agent) in &assets.agents {
        if agent.name.is_empty() {
            continue;
        }
        let entry = Agent {
            uuid: uuid.clone(),
            name: agent.name.clone(),
            icon: agent.icon.clone(),
        };
        agents.insert(uuid.to_ascii_lowercase(), entry.clone());
        insert_key(&mut agents, &key(&agent.name), entry);
    }
    let mut maps = BTreeMap::new();
    for (uuid, map) in &assets.maps {
        if map.name.is_empty() {
            continue;
        }
        let entry = MapRef {
            name: map.name.clone(),
            splash: map.splash.clone(),
        };
        maps.insert(uuid.to_ascii_lowercase(), entry.clone());
        insert_key(&mut maps, &map.key, entry.clone());
        insert_key(&mut maps, &key(&map.name), entry);
    }
    let modes = modes::MODES
        .iter()
        .map(|spec| spec.view(spec.queue))
        .collect();
    let mut weapons = BTreeMap::new();
    for (uuid, weapon) in &assets.weapons {
        if weapon.name.is_empty() {
            continue;
        }
        let entry = WeaponRef {
            name: weapon.name.clone(),
            icon: weapon.icon.clone(),
        };
        weapons.insert(uuid.to_ascii_lowercase(), entry.clone());
        insert_key(&mut weapons, &key(&weapon.name), entry);
    }
    GameData {
        agents,
        maps,
        weapons,
        tiers: assets.tiers.clone(),
        modes,
    }
}

fn insert_key<T: Clone>(target: &mut BTreeMap<String, T>, key: &str, value: T) {
    if !key.is_empty() {
        target.insert(key.to_string(), value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured from `GET https://valorant-api.com/v1/agents` (13.11).
    const AGENTS: &str = r#"{"data":[
      {"uuid":"add6443a-41bd-e414-f6ad-e58d267f4e95","displayName":"Jett",
       "displayIconSmall":"https://media.valorant-api.com/agents/add6443a-41bd-e414-f6ad-e58d267f4e95/displayicon.png",
       "isPlayableCharacter":true},
      {"uuid":"773f0c78-4486-752b-68ef-4585d7f4b848","displayName":"Tejo",
       "displayIconSmall":"https://media.valorant-api.com/agents/773f0c78-4486-752b-68ef-4585d7f4b848/displayicon.png",
       "isPlayableCharacter":true}
    ]}"#;

    /// Captured from `GET https://valorant-api.com/v1/maps` (13.11, trimmed).
    const MAPS: &str = r#"{"data":[
      {"uuid":"7eaecc1b-4337-bbf6-6ab9-04b8f06b3319","displayName":"Ascent",
       "mapUrl":"/Game/Maps/Ascent/Ascent",
       "splash":"https://media.valorant-api.com/maps/7eaecc1b-4337-bbf6-6ab9-04b8f06b3319/splash.png"},
      {"uuid":"6f5f59c6-4c1a-11ec-9f5b-8ce6c9b0f6e0","displayName":"Jam",
       "mapUrl":"/Game/Maps/Jam/Jam",
       "splash":"https://media.valorant-api.com/maps/6f5f59c6-4c1a-11ec-9f5b-8ce6c9b0f6e0/splash.png"},
      {"uuid":"ee613ee9-4c1b-11ec-9f5b-8ce6c9b0f6e0","displayName":"Ability Draft Arena",
       "mapUrl":"/Game/Maps/AbilityDraft/AbilityDraft",
       "splash":"https://media.valorant-api.com/maps/ee613ee9-4c1b-11ec-9f5b-8ce6c9b0f6e0/splash.png"}
    ]}"#;

    /// Captured from `GET /v1/competitivetiers` (13.11, trimmed to three tiers).
    const TIERS: &str = r#"{"data":[{"uuid":"03621f52-342b-cf4e-4f86-9350a49c6d04","tiers":[
      {"tier":0,"tierName":"UNRANKED","color":"5a5a5a","largeIcon":null},
      {"tier":9,"tierName":"SILVER 3","color":"8a6a3d","largeIcon":"https://media.valorant-api.com/competitivetiers/x/9/largeicon.png"},
      {"tier":20,"tierName":"ASCENDANT 2","color":"2ec4a6","largeIcon":"https://media.valorant-api.com/competitivetiers/x/20/largeicon.png"}
    ]}]}"#;

    fn assets() -> Assets {
        let mut assets = Assets {
            agents: crate::assets::parse_agents(&serde_json::from_str(AGENTS).unwrap()),
            maps: crate::assets::parse_maps(&serde_json::from_str(MAPS).unwrap()),
            tiers: crate::assets::parse_tiers(&serde_json::from_str(TIERS).unwrap()),
            ..Assets::default()
        };
        assets.fetched_at = 1;
        assets
    }

    #[test]
    fn keys_collapse_uuids_paths_and_names() {
        assert_eq!(key("/Game/Maps/Jam/Jam"), "jam");
        assert_eq!(key("/Game/Maps/Jam/Jam.Jam_C"), "jam");
        assert_eq!(key("  Ascent "), "ascent");
        assert_eq!(
            key("ADD6443A-41BD-E414-F6AD-E58D267F4E95"),
            "add6443a-41bd-e414-f6ad-e58d267f4e95"
        );
        assert_eq!(key(""), "");
    }

    #[test]
    fn agents_resolve_from_uuids_paths_and_names() {
        let assets = assets();
        assert_eq!(
            agent(&assets, "add6443a-41bd-e414-f6ad-e58d267f4e95").name,
            "Jett"
        );
        assert_eq!(
            agent(&assets, "ADD6443A-41BD-E414-F6AD-E58D267F4E95").name,
            "Jett",
            "an upper-cased uuid from an older payload still resolves"
        );
        assert_eq!(agent(&assets, "jett").name, "Jett");
        assert_eq!(
            agent(&assets, "/Game/Characters/Tejo/Tejo").name,
            "Tejo",
            "blueprint paths are normalised to the agent name"
        );
        assert!(agent(&assets, "not-an-agent").name.is_empty());
        assert!(agent(&assets, "").name.is_empty());
    }

    #[test]
    fn maps_resolve_from_the_paths_riot_actually_sends() {
        let assets = assets();
        // `matchInfo.mapId` in every 2026 payload is a blueprint path, not a uuid.
        assert_eq!(map_name(&assets, "/Game/Maps/Jam/Jam"), "Jam");
        assert_eq!(
            map_name(&assets, "/Game/Maps/AbilityDraft/AbilityDraft"),
            "Ability Draft Arena"
        );
        assert_eq!(map_name(&assets, "/Game/Maps/Ascent/Ascent"), "Ascent");
        assert_eq!(
            map_name(&assets, "7eaecc1b-4337-bbf6-6ab9-04b8f06b3319"),
            "Ascent",
            "uuid lookups keep working"
        );
        assert_eq!(map_name(&assets, "Ascent"), "Ascent");
        assert_eq!(map_name(&assets, "/Game/Maps/Nope/Nope"), "");
    }

    #[test]
    fn map_splash_travels_with_the_name() {
        let assets = assets();
        let jam = map(&assets, "/Game/Maps/Jam/Jam").expect("jam is known");
        assert_eq!(jam.name, "Jam");
        assert!(jam.splash.ends_with("/splash.png"));
    }

    #[test]
    fn tiers_come_from_the_parsed_ladder() {
        let assets = assets();
        assert_eq!(tier(&assets, 9).name, "Silver 3");
        assert_eq!(tier(&assets, 20).name, "Ascendant 2");
        assert_eq!(tier(&assets, 0).name, "Unranked");
        // Unknown tiers still render a name rather than an empty badge.
        assert_eq!(tier(&assets, 99).name, "Unknown");
    }

    #[test]
    fn the_frontend_payload_is_keyed_by_every_alias() {
        let data = game_data(&assets());
        assert_eq!(data.agents.len(), 4, "two uuids and two names");
        // Every map answers to its uuid plus one normalised key: the blueprint
        // path and the display name collapse onto the same key ("Jam" ->
        // "jam"), while "Ability Draft Arena" keeps a second one.
        assert_eq!(data.maps.len(), 7);
        assert_eq!(
            data.agents.get("jett").map(|a| a.name.as_str()),
            Some("Jett")
        );
        assert_eq!(data.maps.get("jam").map(|m| m.name.as_str()), Some("Jam"));
        assert_eq!(
            data.maps.get("abilitydraft").map(|m| m.name.as_str()),
            Some("Ability Draft Arena")
        );
        assert!(
            data.modes.iter().any(|mode| mode.queue == "deathmatch"),
            "modes travel with the static data so the UI labels them"
        );
    }

    #[test]
    fn an_empty_cache_produces_an_empty_payload_without_panicking() {
        let data = game_data(&Assets::default());
        assert!(data.agents.is_empty() && data.maps.is_empty());
        assert!(!data.modes.is_empty(), "modes are compiled in");
    }
}
