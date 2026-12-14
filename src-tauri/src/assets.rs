//! Static assets from valorant-api.com (no API key required).
//!
//! Five documents are fetched once per 24h and cached on disk:
//! `/v1/agents` (icons), `/v1/competitivetiers` (rank names + badges),
//! `/v1/maps` (names + splashes), `/v1/playercards` (profile art) and
//! `/v1/weapons` (kill icons). The client version used for
//! `X-Riot-ClientVersion` comes from `/v1/version`.
//!
//! Everything degrades: with no cache and no network the app still runs and
//! shows rank names from a built-in fallback table with no badge images.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::endpoints;
use crate::error::Result;
use crate::http::Http;
use crate::util::{json_i64, json_path, json_str, read_json_file, unix_now, write_json_file};

/// How long the on-disk asset cache stays authoritative.
pub const ASSET_TTL_SECS: i64 = 24 * 60 * 60;
/// Cache schema; bump when the shape changes.
///
/// v2: the agent table now stores **every** entry from `/v1/agents`, including
/// the non-playable clones (Ability Draft Arena reports one as `characterId`).
/// A v1 file holds only playable agents, so it is discarded rather than reused.
/// v3: player cards and weapons were added; older files lack them, so they are
/// rebuilt once rather than served with empty hero art.
/// v4: skin levels and bundles were added for the store page.
const SCHEMA: u32 = 4;

/// One playable agent.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Agent {
    /// Agent uuid, as used by pregame/core-game rosters.
    pub uuid: String,
    /// Display name.
    pub name: String,
    /// Small portrait URL.
    pub icon: String,
}

/// One competitive tier (0 = unranked, 1..=24 divisions, 25/26 Radiant).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Tier {
    /// Tier index as reported by MMR.
    pub tier: i64,
    /// e.g. "Diamond 2", "Radiant".
    pub name: String,
    /// Badge image URL.
    pub icon: String,
    /// Badge accent colour (`#rrggbb`).
    pub color: String,
}

/// One map, resolved by uuid, blueprint path or name.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct MapAsset {
    /// Map uuid.
    pub uuid: String,
    /// Display name, e.g. `Jam`.
    pub name: String,
    /// Splash image URL.
    pub splash: String,
    /// Normalised lookup key: the map's blueprint tail, lowercased
    /// (`/Game/Maps/Jam/Jam` -> `jam`). This is what `matchInfo.mapId` carries.
    pub key: String,
}

/// One player card: the art behind the profile hero.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Card {
    /// Card uuid, as carried by `PlayerIdentity.PlayerCardID`.
    pub uuid: String,
    /// Square avatar art (`smallArt`).
    pub small: String,
    /// Wide hero art (`wideArt`), falling back to `largeArt`.
    pub wide: String,
}

/// One weapon, used by the "top weapons" roll-up.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Weapon {
    /// Weapon uuid, as carried by `finishingDamage.damageItem`.
    pub uuid: String,
    /// Display name, e.g. `Vandal`.
    pub name: String,
    /// Kill-feed icon (white silhouette).
    pub icon: String,
    /// Category, e.g. `EEquippableCategory::Rifle`.
    pub category: String,
}

/// One weapon skin, keyed by its **level** uuid.
///
/// Store offers reference skin levels, not skins, so the lookup key is the level
/// and the name/art come from the parent skin: that is what the game shows on a
/// store card.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Skin {
    /// Level uuid, i.e. the store offer id.
    pub level: String,
    /// Parent skin uuid.
    pub skin: String,
    /// Parent skin name, without the level suffix.
    pub name: String,
    /// Parent skin art, falling back to the level art.
    pub icon: String,
}

/// One store bundle (a rotating set of skins).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct BundleAsset {
    /// Bundle uuid.
    pub uuid: String,
    /// Display name.
    pub name: String,
    /// Wide bundle art.
    pub icon: String,
}

/// Everything static the UI needs.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Assets {
    /// Unix seconds of the last successful fetch.
    pub fetched_at: i64,
    /// `X-Riot-ClientVersion` value.
    pub client_version: String,
    /// Agents by uuid.
    pub agents: BTreeMap<String, Agent>,
    /// Tier ladder.
    pub tiers: Vec<Tier>,
    /// Maps by uuid.
    pub maps: BTreeMap<String, MapAsset>,
    /// Player cards by uuid.
    pub cards: BTreeMap<String, Card>,
    /// Weapons by uuid.
    pub weapons: BTreeMap<String, Weapon>,
    /// Weapon skins by skin-level uuid (store offers carry levels).
    pub skins: BTreeMap<String, Skin>,
    /// Store bundles by uuid.
    pub bundles: BTreeMap<String, BundleAsset>,
}

impl Assets {
    /// True when the cache has usable content (not just a version string).
    pub fn is_populated(&self) -> bool {
        !self.agents.is_empty() || !self.tiers.is_empty()
    }

    /// True when the cache is younger than the TTL.
    pub fn is_fresh(&self, now: i64) -> bool {
        self.is_populated() && now - self.fetched_at < ASSET_TTL_SECS
    }

    /// Agent for a uuid, blueprint path or name (see [`crate::gamedata`]).
    pub fn agent(&self, raw: &str) -> Agent {
        crate::gamedata::agent(self, raw)
    }

    /// Tier view with fallback naming when the ladder is missing.
    pub fn tier(&self, tier: i64) -> Tier {
        if let Some(found) = self.tiers.iter().find(|t| t.tier == tier) {
            return found.clone();
        }
        Tier {
            tier,
            name: fallback_tier_name(tier),
            icon: String::new(),
            color: fallback_tier_color(tier).to_string(),
        }
    }

    /// Map display name for a uuid, blueprint path or name; empty when unknown.
    pub fn map(&self, raw: &str) -> String {
        crate::gamedata::map_name(self, raw)
    }

    /// Full map record (name + splash), when the id resolves.
    pub fn map_asset(&self, raw: &str) -> Option<&MapAsset> {
        crate::gamedata::map(self, raw)
    }

    /// Player card art for a card uuid; empty strings when unknown.
    pub fn card(&self, raw: &str) -> Card {
        crate::gamedata::card(self, raw)
    }

    /// Weapon name + icon for a weapon uuid; empty strings when unknown.
    pub fn weapon(&self, raw: &str) -> Weapon {
        crate::gamedata::weapon(self, raw)
    }
}

/// Rank name for a tier index, used when no asset cache exists.
///
/// The live ladder is 0-2 unranked placeholders, 3-26 the eight divisions and
/// 27 Radiant. Anything else renders as `Unknown`.
pub fn fallback_tier_name(tier: i64) -> String {
    const DIVISIONS: [&str; 8] = [
        "Iron",
        "Bronze",
        "Silver",
        "Gold",
        "Platinum",
        "Diamond",
        "Ascendant",
        "Immortal",
    ];
    match tier {
        0..=2 => "Unranked".to_string(),
        3..=26 => {
            let index = usize::try_from((tier - 3) / 3).unwrap_or_default();
            let division = (tier - 3) % 3 + 1;
            let name = DIVISIONS.get(index).copied().unwrap_or("Unranked");
            format!("{name} {division}")
        }
        27 => "Radiant".to_string(),
        _ => "Unknown".to_string(),
    }
}

/// Normalises tier names from the API (`"IRON 1"`, `"Unranked1"`) for display.
fn normalize_tier_name(raw: &str) -> String {
    if raw.to_ascii_lowercase().starts_with("unranked") || raw.eq_ignore_ascii_case("unused") {
        return "Unranked".to_string();
    }
    raw.split_whitespace()
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    let mut word = first.to_uppercase().collect::<String>();
                    word.push_str(&chars.as_str().to_lowercase());
                    word
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Accent colour for a tier index, used when no asset cache exists.
pub fn fallback_tier_color(tier: i64) -> &'static str {
    match tier {
        0..=5 => "#8a8a8a",
        6..=8 => "#a97142",
        9..=11 => "#c8c8c8",
        12..=14 => "#e0b34f",
        15..=17 => "#4fc3d9",
        18..=20 => "#c77dff",
        21..=23 => "#2ec4a6",
        24..=26 => "#e63946",
        _ => "#ffe066",
    }
}

/// Parses `/v1/version`.
pub fn parse_version(value: &Value) -> Option<String> {
    json_path(value, &["data", "riotClientVersion"])
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string)
}

/// Parses `/v1/agents`.
pub fn parse_agents(value: &Value) -> BTreeMap<String, Agent> {
    let mut agents = BTreeMap::new();
    let Some(list) = value.get("data").and_then(Value::as_array) else {
        return agents;
    };
    for entry in list {
        let Some(uuid) = json_str(entry, "uuid") else {
            continue;
        };
        let name = json_str(entry, "displayName").unwrap_or_default();
        let icon = json_str(entry, "displayIconSmall")
            .or_else(|| json_str(entry, "displayIcon"))
            .unwrap_or_default()
            .replace("http://", "https://");
        agents.insert(uuid.clone(), Agent { uuid, name, icon });
    }
    agents
}

/// Parses `/v1/competitivetiers`, keeping the newest ladder.
pub fn parse_tiers(value: &Value) -> Vec<Tier> {
    let Some(list) = value.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    // The API returns every historical tier set; the last one is current.
    let Some(set) = list.last() else {
        return Vec::new();
    };
    let set_uuid = json_str(set, "uuid").unwrap_or_default();
    let Some(tiers) = set.get("tiers").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(tiers.len());
    for entry in tiers {
        let Some(tier) = json_i64(entry, "tier") else {
            continue;
        };
        let name = json_str(entry, "tierName")
            .map(|raw| normalize_tier_name(&raw))
            .unwrap_or_else(|| fallback_tier_name(tier));
        let icon = json_str(entry, "largeIcon")
            .or_else(|| json_str(entry, "smallIcon"))
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| {
                if set_uuid.is_empty() {
                    String::new()
                } else {
                    format!(
                        "https://media.valorant-api.com/competitivetiers/{set_uuid}/{tier}/largeicon.png"
                    )
                }
            });
        out.push(Tier {
            tier,
            name,
            icon,
            color: normalize_color(json_str(entry, "color").as_deref()).to_string(),
        });
    }
    out
}

/// Parses `/v1/maps`.
///
/// `mapUrl` (`/Game/Maps/Jam/Jam`) is kept as a normalised key because every
/// 2026 match payload reports `mapId` in that form, not as a uuid.
pub fn parse_maps(value: &Value) -> BTreeMap<String, MapAsset> {
    let mut maps = BTreeMap::new();
    let Some(list) = value.get("data").and_then(Value::as_array) else {
        return maps;
    };
    for entry in list {
        let Some(uuid) = json_str(entry, "uuid") else {
            continue;
        };
        let Some(name) = json_str(entry, "displayName").filter(|name| !name.is_empty()) else {
            continue;
        };
        let map_url = json_str(entry, "mapUrl").unwrap_or_default();
        let splash = json_str(entry, "splash")
            .or_else(|| json_str(entry, "listViewIcon"))
            .unwrap_or_default()
            .replace("http://", "https://");
        let key = crate::gamedata::key(&map_url);
        maps.insert(
            uuid.clone(),
            MapAsset {
                uuid,
                name,
                splash,
                key,
            },
        );
    }
    maps
}

/// Parses `/v1/playercards`.
///
/// Only the three art URLs are kept: the document carries 1 000+ cards with
/// themes and asset paths the UI never renders, and this table is written to
/// disk on every asset refresh.
pub fn parse_cards(value: &Value) -> BTreeMap<String, Card> {
    let mut cards = BTreeMap::new();
    let Some(list) = value.get("data").and_then(Value::as_array) else {
        return cards;
    };
    for entry in list {
        let Some(uuid) = json_str(entry, "uuid") else {
            continue;
        };
        let clean = |field: &str| -> String {
            json_str(entry, field)
                .unwrap_or_default()
                .replace("http://", "https://")
        };
        let wide = clean("wideArt");
        let wide = if wide.is_empty() {
            clean("largeArt")
        } else {
            wide
        };
        let mut small = clean("smallArt");
        if small.is_empty() {
            small = clean("displayIcon");
        }
        if small.is_empty() && wide.is_empty() {
            continue;
        }
        cards.insert(uuid.clone(), Card { uuid, small, wide });
    }
    cards
}

/// Parses `/v1/weapons`, keyed by the uuid `finishingDamage.damageItem` uses.
pub fn parse_weapons(value: &Value) -> BTreeMap<String, Weapon> {
    let mut weapons = BTreeMap::new();
    let Some(list) = value.get("data").and_then(Value::as_array) else {
        return weapons;
    };
    for entry in list {
        let Some(uuid) = json_str(entry, "uuid") else {
            continue;
        };
        let Some(name) = json_str(entry, "displayName").filter(|name| !name.is_empty()) else {
            continue;
        };
        let icon = json_str(entry, "displayIcon")
            .or_else(|| json_str(entry, "killStreamIcon"))
            .unwrap_or_default()
            .replace("http://", "https://");
        let category = json_str(entry, "category").unwrap_or_default();
        weapons.insert(
            uuid.clone(),
            Weapon {
                uuid,
                name,
                icon,
                category,
            },
        );
    }
    weapons
}

/// Parses the skin tree out of `/v1/weapons`.
///
/// The endpoint already nests every skin with its levels, so no second call to
/// `/v1/weapons/skinlevels` is needed: the level uuid keys the map and the
/// parent skin supplies the name and art a store card shows.
pub fn parse_skins(value: &Value) -> BTreeMap<String, Skin> {
    let mut skins = BTreeMap::new();
    let Some(list) = value.get("data").and_then(Value::as_array) else {
        return skins;
    };
    for weapon in list {
        let Some(entries) = weapon.get("skins").and_then(Value::as_array) else {
            continue;
        };
        for skin in entries {
            let Some(skin_uuid) = json_str(skin, "uuid") else {
                continue;
            };
            let name = json_str(skin, "displayName").unwrap_or_default();
            let skin_icon = json_str(skin, "displayIcon").unwrap_or_default();
            let Some(levels) = skin.get("levels").and_then(Value::as_array) else {
                continue;
            };
            for level in levels {
                let Some(level_uuid) = json_str(level, "uuid") else {
                    continue;
                };
                let icon = if skin_icon.is_empty() {
                    json_str(level, "displayIcon").unwrap_or_default()
                } else {
                    skin_icon.clone()
                }
                .replace("http://", "https://");
                skins.insert(
                    level_uuid.clone(),
                    Skin {
                        level: level_uuid,
                        skin: skin_uuid.clone(),
                        name: name.clone(),
                        icon,
                    },
                );
            }
        }
    }
    skins
}

/// Parses `/v1/bundles`.
pub fn parse_bundles(value: &Value) -> BTreeMap<String, BundleAsset> {
    let mut bundles = BTreeMap::new();
    let Some(list) = value.get("data").and_then(Value::as_array) else {
        return bundles;
    };
    for entry in list {
        let Some(uuid) = json_str(entry, "uuid") else {
            continue;
        };
        let Some(name) = json_str(entry, "displayName").filter(|name| !name.is_empty()) else {
            continue;
        };
        let icon = json_str(entry, "displayIcon")
            .or_else(|| json_str(entry, "displayIcon2"))
            .unwrap_or_default()
            .replace("http://", "https://");
        bundles.insert(uuid.clone(), BundleAsset { uuid, name, icon });
    }
    bundles
}

fn normalize_color(raw: Option<&str>) -> &'static str {
    // The API writes colours without a leading '#'; map the handful it uses to
    // static strings so no allocation is needed at render time.
    const PALETTE: [(&str, &str); 9] = [
        ("5a5a5a", "#8a8a8a"),
        ("8a6a3d", "#a97142"),
        ("c8c8c8", "#c8c8c8"),
        ("d0a247", "#e0b34f"),
        ("3fb0c4", "#4fc3d9"),
        ("c77dff", "#c77dff"),
        ("2ec4a6", "#2ec4a6"),
        ("e63946", "#e63946"),
        ("ffe066", "#ffe066"),
    ];
    let Some(raw) = raw else {
        return "#6b7280";
    };
    let cleaned = raw.trim_start_matches('#').trim_start_matches("0x");
    PALETTE
        .iter()
        .find(|(hex, _)| hex.eq_ignore_ascii_case(cleaned))
        .map_or("#6b7280", |(_, color)| *color)
}

/// A small built-in agent table used when the asset cache is empty and the
/// network is unavailable (offline mock mode). Icons point at the same public
/// CDN the fetched data uses; a wrong URL only costs one 404 image.
pub fn fallback_agents() -> BTreeMap<String, Agent> {
    const AGENT_IDS: [(&str, &str); 12] = [
        ("add6443a-41bd-e414-f6ad-e58d267f4e95", "Jett"),
        ("320b2a48-4d9b-a075-30f1-1f93a9b638fa", "Sova"),
        ("569fdd95-4d10-43ab-ca70-79becc718b46", "Sage"),
        ("9f0d8ba9-4140-b941-57d3-a7ad57c6b417", "Brimstone"),
        ("117ed9e3-49f3-6512-3ccf-0cada7e3823b", "Cypher"),
        ("a3bfb853-43b2-7238-a4f1-ad90e9e46bcc", "Reyna"),
        ("1e58de9c-4950-5125-93e9-a0aee9f98746", "Killjoy"),
        ("8e253930-4c05-31dd-1b6c-968525494517", "Omen"),
        ("f94b4a05-344c-4f1a-9e05-6d0bd0e34c9a", "Raze"),
        ("707eab51-4836-f488-046a-cda6bf494859", "Viper"),
        ("5f8d3a7f-467b-97f3-062c-13acf203c006", "Breach"),
        ("eb75d31e-1ce4-4d01-92d2-8f60a1a5b8a1", "Phoenix"),
    ];
    AGENT_IDS
        .iter()
        .map(|(uuid, name)| {
            (
                (*uuid).to_string(),
                Agent {
                    uuid: (*uuid).to_string(),
                    name: (*name).to_string(),
                    icon: format!("https://media.valorant-api.com/agents/{uuid}/displayicon.png"),
                },
            )
        })
        .collect()
}

/// Result of a static-asset refresh.
pub struct AssetFetch {
    /// Whatever could be loaded.
    pub assets: Assets,
    /// Non-fatal failures, surfaced in the diagnostics strip.
    pub errors: Vec<String>,
}

/// Fetches version, agents, tiers, maps, cards and weapons concurrently.
///
/// Partial failures are tolerated: a lobby with rank names but no agent icons is
/// far better than no lobby at all.
pub async fn fetch(http: &Http) -> AssetFetch {
    let (version, agents, tiers, maps, cards, weapons, bundles) = tokio::join!(
        http.assets_get::<Value>(endpoints::path::VERSION),
        http.assets_get::<Value>(endpoints::path::AGENTS),
        http.assets_get::<Value>(endpoints::path::COMPETITIVE_TIERS),
        http.assets_get::<Value>(endpoints::path::MAPS),
        http.assets_get::<Value>(endpoints::path::PLAYER_CARDS),
        http.assets_get::<Value>(endpoints::path::WEAPONS),
        http.assets_get::<Value>(endpoints::path::BUNDLES),
    );

    let mut errors = Vec::new();
    let mut assets = Assets::default();

    match version {
        Ok(value) => {
            assets.client_version = parse_version(&value).unwrap_or_default();
        }
        Err(err) => errors.push(format!("version: {}", err.kind())),
    }
    if assets.client_version.is_empty() {
        assets.client_version = endpoints::CLIENT_VERSION_FALLBACK.to_string();
    }

    match agents {
        Ok(value) => assets.agents = parse_agents(&value),
        Err(err) => errors.push(format!("agents: {}", err.kind())),
    }
    match tiers {
        Ok(value) => assets.tiers = parse_tiers(&value),
        Err(err) => errors.push(format!("tiers: {}", err.kind())),
    }
    match maps {
        Ok(value) => assets.maps = parse_maps(&value),
        Err(err) => errors.push(format!("maps: {}", err.kind())),
    }
    match cards {
        Ok(value) => assets.cards = parse_cards(&value),
        Err(err) => errors.push(format!("cards: {}", err.kind())),
    }
    match weapons {
        Ok(value) => {
            assets.weapons = parse_weapons(&value);
            assets.skins = parse_skins(&value);
        }
        Err(err) => errors.push(format!("weapons: {}", err.kind())),
    }
    match bundles {
        Ok(value) => assets.bundles = parse_bundles(&value),
        Err(err) => errors.push(format!("bundles: {}", err.kind())),
    }

    if assets.is_populated() {
        assets.fetched_at = unix_now();
    }
    AssetFetch { assets, errors }
}

/// On-disk wrapper so the schema can be versioned.
#[derive(Debug, Serialize, Deserialize)]
struct AssetFile {
    schema: u32,
    assets: Assets,
}

/// Loads the asset cache, ignoring obsolete or corrupt files.
pub fn load_cache(path: &std::path::Path) -> Option<Assets> {
    let file: AssetFile = read_json_file(path)?;
    if file.schema != SCHEMA {
        return None;
    }
    Some(file.assets)
}

/// Persists the asset cache.
pub fn save_cache(path: &std::path::Path, assets: &Assets) -> Result<()> {
    let file = AssetFile {
        schema: SCHEMA,
        assets: assets.clone(),
    };
    write_json_file(path, &file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_names_cover_the_whole_ladder() {
        assert_eq!(fallback_tier_name(0), "Unranked");
        assert_eq!(fallback_tier_name(2), "Unranked");
        assert_eq!(fallback_tier_name(3), "Iron 1");
        assert_eq!(fallback_tier_name(5), "Iron 3");
        assert_eq!(fallback_tier_name(6), "Bronze 1");
        assert_eq!(fallback_tier_name(14), "Gold 3");
        assert_eq!(fallback_tier_name(17), "Platinum 3");
        assert_eq!(fallback_tier_name(20), "Diamond 3");
        assert_eq!(fallback_tier_name(23), "Ascendant 3");
        assert_eq!(fallback_tier_name(26), "Immortal 3");
        assert_eq!(fallback_tier_name(27), "Radiant");
        assert_eq!(fallback_tier_name(99), "Unknown");
        for tier in 0..=27 {
            assert!(!fallback_tier_name(tier).is_empty());
            assert!(fallback_tier_color(tier).starts_with('#'));
        }
    }

    #[test]
    fn tier_names_are_normalised_for_display() {
        assert_eq!(normalize_tier_name("IRON 1"), "Iron 1");
        assert_eq!(normalize_tier_name("RADIANT"), "Radiant");
        assert_eq!(normalize_tier_name("Unranked1"), "Unranked");
        assert_eq!(normalize_tier_name("UNRANKED"), "Unranked");
        assert_eq!(normalize_tier_name("Unused"), "Unranked");
        assert_eq!(normalize_tier_name("DIAMOND 3"), "Diamond 3");
    }

    #[test]
    fn parses_version_payload() {
        let value: Value = serde_json::from_str(
            r#"{"status":200,"data":{"riotClientVersion":"release-13.11-shipping-8-6022148"}}"#,
        )
        .unwrap();
        assert_eq!(
            parse_version(&value).as_deref(),
            Some("release-13.11-shipping-8-6022148")
        );
        assert_eq!(parse_version(&serde_json::json!({})), None);
    }

    #[test]
    fn parses_agent_list_and_ignores_junk() {
        let value: Value = serde_json::from_str(
            r#"{"status":200,"data":[
                {"uuid":"a1","displayName":"Jett","displayIconSmall":"http://media/x.png"},
                {"uuid":"a2","displayName":"Sova"},
                {"displayName":"NoUuid"}
            ]}"#,
        )
        .unwrap();
        let agents = parse_agents(&value);
        assert_eq!(agents.len(), 2);
        assert_eq!(agents["a1"].name, "Jett");
        // http:// is upgraded so the CSP can stay https-only.
        assert_eq!(agents["a1"].icon, "https://media/x.png");
        assert_eq!(agents["a2"].icon, "");
    }

    #[test]
    fn non_playable_agent_clones_still_resolve() {
        // Ability Draft Arena reports the non-playable KAY/O clone
        // (`773f0c78…`) as `characterId`; the playable entry has a different
        // uuid, so both have to be in the table for the icon to render.
        let payload: Value = serde_json::from_str(
            r#"{"data":[
                {"uuid":"601dbbe7-43ce-be57-2a40-4abd24953621","displayName":"KAY/O",
                 "isPlayableCharacter":true,"displayIconSmall":"http://x/kayo.png"},
                {"uuid":"773f0c78-4486-752b-68ef-4585d7f4b848","displayName":"KAY/O",
                 "isPlayableCharacter":false,"displayIconSmall":"http://x/kayo-draft.png"}
            ]}"#,
        )
        .expect("fixture");
        let agents = parse_agents(&payload);
        assert_eq!(agents.len(), 2);
        assert_eq!(agents["601dbbe7-43ce-be57-2a40-4abd24953621"].name, "KAY/O");
        assert_eq!(agents["773f0c78-4486-752b-68ef-4585d7f4b848"].name, "KAY/O");
        assert!(agents["773f0c78-4486-752b-68ef-4585d7f4b848"]
            .icon
            .starts_with("https://"));
    }

    #[test]
    fn parses_newest_tier_ladder_with_icons() {
        let value: Value = serde_json::from_str(
            r#"{"status":200,"data":[
                {"uuid":"old","tiers":[{"tier":0,"tierName":"Unranked"}]},
                {"uuid":"new","tiers":[
                    {"tier":0,"tierName":"Unranked","color":"5a5a5a"},
                    {"tier":25,"tierName":"Radiant","largeIcon":"https://media/r.png","color":"ffe066"}
                ]}
            ]}"#,
        )
        .unwrap();
        let tiers = parse_tiers(&value);
        assert_eq!(tiers.len(), 2);
        assert_eq!(tiers[0].name, "Unranked");
        assert_eq!(tiers[1].icon, "https://media/r.png");
        assert_eq!(tiers[1].color, "#ffe066");
        assert_eq!(tiers[0].color, "#8a8a8a");
    }

    #[test]
    fn tier_lookup_falls_back_when_assets_missing() {
        let assets = Assets::default();
        let tier = assets.tier(18);
        assert_eq!(tier.name, "Diamond 1");
        assert!(tier.icon.is_empty());
        assert!(assets.agent("unknown").name.is_empty());
        assert_eq!(assets.map("nope"), "");
        assert!(!assets.is_populated());
    }

    #[test]
    fn asset_cache_round_trip_and_schema_guard() {
        let dir = std::env::temp_dir().join(format!("valoradar-assets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("assets.json");

        let mut assets = Assets {
            fetched_at: unix_now(),
            client_version: "v".into(),
            ..Assets::default()
        };
        assets.tiers.push(Tier {
            tier: 25,
            name: "Radiant".into(),
            icon: "i".into(),
            color: "#ffe066".into(),
        });
        save_cache(&path, &assets).unwrap();
        let loaded = load_cache(&path).expect("cache should load");
        assert_eq!(loaded.tiers.len(), 1);
        assert!(loaded.is_fresh(unix_now()));

        std::fs::write(&path, br#"{"schema":999,"assets":{}}"#).unwrap();
        assert!(load_cache(&path).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn stale_cache_is_not_fresh() {
        let assets = Assets {
            fetched_at: unix_now() - ASSET_TTL_SECS - 1,
            tiers: vec![Tier::default()],
            ..Assets::default()
        };
        assert!(!assets.is_fresh(unix_now()));
    }

    #[test]
    fn parses_player_cards_with_art_fallbacks() {
        let value: Value = serde_json::from_str(
            r#"{"data":[
              {"uuid":"c1","displayName":"Dayglo","smallArt":"http://x/small.png",
               "wideArt":"http://x/wide.png","largeArt":"http://x/large.png"},
              {"uuid":"c2","displayName":"Old","smallArt":"","displayIcon":"http://x/icon.png",
               "wideArt":"","largeArt":"http://x/large2.png"},
              {"uuid":"c3","displayName":"Nothing"}
            ]}"#,
        )
        .unwrap();
        let cards = parse_cards(&value);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards["c1"].small, "https://x/small.png");
        assert_eq!(cards["c1"].wide, "https://x/wide.png");
        // A card that only ships largeArt still gets a hero image, and
        // displayIcon stands in for the avatar.
        assert_eq!(cards["c2"].wide, "https://x/large2.png");
        assert_eq!(cards["c2"].small, "https://x/icon.png");
    }

    #[test]
    fn parses_weapons_by_uuid() {
        let value: Value = serde_json::from_str(
            r#"{"data":[
              {"uuid":"9c82e19d-4575-0200-1a81-3eacf00cf872","displayName":"Vandal",
               "category":"EEquippableCategory::Rifle",
               "displayIcon":"http://media/vandal.png"},
              {"uuid":"no-name","displayName":""}
            ]}"#,
        )
        .unwrap();
        let weapons = parse_weapons(&value);
        assert_eq!(weapons.len(), 1);
        assert_eq!(
            weapons["9c82e19d-4575-0200-1a81-3eacf00cf872"].name,
            "Vandal"
        );
        assert_eq!(
            weapons["9c82e19d-4575-0200-1a81-3eacf00cf872"].icon,
            "https://media/vandal.png"
        );
    }
}
