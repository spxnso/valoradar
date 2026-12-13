//! Player profiles: the same data as the own profile, for any PUUID.
//!
//! Sources are the ones the engine already uses (MMR, competitive updates,
//! match history, match details); this module only reshapes them around a
//! single player and adds the two roll-ups a profile page needs (most played
//! agents, recent maps).
//!
//! "Search by Riot ID" is answered from the local directory: Riot's game API
//! resolves PUUIDs to Riot IDs, never the other way round, so the honest
//! implementation is a search over the players Valoradar has actually seen.
//! Profiles with no public data come back with empty roll-ups and dashes, never
//! an error.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::assets::Assets;
use crate::cache::CachedPlayer;
use crate::endpoints;
use crate::http::RiotAuth;
use crate::modes;
use crate::shared::{read, MatchRow, Shared};
use crate::stats::{self, MatchDetail, RecentStats};
use crate::util::{round_one, unix_now};

/// Matches a profile page loads. Ten keeps the request count identical to the
/// own-profile refresh and still fills every card.
const MATCHES: usize = 10;
/// RR points for the graph.
const RR_POINTS: usize = 20;
/// Agents and maps listed in the roll-ups.
const ROLLUP: usize = 5;
/// A profile is reused for this long before it is fetched again, so clicking
/// back and forth between the same two players costs nothing.
pub const PROFILE_TTL_SECS: i64 = 300;

/// One player's season, as its profile page renders it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerProfile {
    /// PUUID.
    pub puuid: String,
    /// Riot ID name.
    pub name: String,
    /// Riot ID tag.
    pub tag: String,
    /// Account level, `None` when hidden.
    pub level: Option<i64>,
    /// Tier index.
    pub rank_tier: i64,
    /// Rank name.
    pub rank_name: String,
    /// Badge URL.
    pub rank_icon: String,
    /// Badge colour.
    pub rank_color: String,
    /// Peak rank name.
    pub peak_name: String,
    /// Ranked rating, `None` for an unranked player.
    pub rr: Option<i64>,
    /// RR of the last game.
    pub rr_delta: Option<i64>,
    /// Wins this act.
    pub wins: i64,
    /// K/D over the loaded matches.
    pub kd: Option<f64>,
    /// Win rate over the loaded matches.
    pub win_rate: Option<f64>,
    /// Headshot share over the loaded matches.
    pub hs_pct: Option<f64>,
    /// Matches the roll-ups are computed from.
    pub sample: u32,
    /// RR curve, oldest first.
    pub rr_history: Vec<crate::stats::RrPoint>,
    /// Recent matches, newest first.
    pub recent_matches: Vec<MatchRow>,
    /// Most played agents.
    pub agents: Vec<AgentStat>,
    /// Most played maps.
    pub maps: Vec<MapStat>,
    /// Unix seconds of the fetch.
    pub updated_at: i64,
    /// True for the local player.
    pub is_self: bool,
}

/// Per-agent roll-up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStat {
    /// Agent uuid.
    pub agent_id: String,
    /// Display name.
    pub name: String,
    /// Portrait URL.
    pub icon: String,
    /// Matches played.
    pub matches: u32,
    /// K/D across those matches.
    pub kd: Option<f64>,
    /// Win rate across those matches.
    pub win_rate: Option<f64>,
    /// Headshot share across those matches.
    pub hs_pct: Option<f64>,
}

/// Per-map roll-up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapStat {
    /// Raw map id.
    pub map_id: String,
    /// Display name.
    pub name: String,
    /// Splash URL.
    pub splash: String,
    /// Matches played.
    pub matches: u32,
    /// Win rate on that map.
    pub win_rate: Option<f64>,
}

/// One row of the search results.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryEntry {
    /// PUUID.
    pub puuid: String,
    /// Riot ID name.
    pub name: String,
    /// Riot ID tag.
    pub tag: String,
    /// Last known tier (0 when unknown).
    pub rank_tier: i64,
    /// Last seen, unix seconds.
    pub seen_at: i64,
    /// True for the local player.
    pub is_self: bool,
}

/// Riot ID parts of the player a profile is built for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Identity<'a> {
    /// PUUID.
    pub puuid: &'a str,
    /// Game name, empty when unknown.
    pub name: &'a str,
    /// Tag line, empty when unknown.
    pub tag: &'a str,
}

/// Builds the in-memory profile of a player from already-fetched payloads.
///
/// Kept pure so the roll-up logic is unit-tested against captured payloads
/// rather than through the network.
pub fn assemble(
    who: Identity<'_>,
    mmr: &Value,
    updates: &Value,
    details: &[MatchDetail],
    assets: &Assets,
    now: i64,
) -> PlayerProfile {
    let Identity { puuid, name, tag } = who;
    let rank = stats::parse_rank(mmr);
    let tier = assets.tier(rank.tier);
    let recent = stats::aggregate(details, MATCHES);
    let mut history = stats::parse_rr_history(updates);
    history.reverse();

    let rows: Vec<MatchRow> = details
        .iter()
        .map(|detail| crate::profile::row_for(detail, assets, &history))
        .collect();

    PlayerProfile {
        puuid: puuid.to_string(),
        name: name.to_string(),
        tag: tag.to_string(),
        level: Some(rank.level).filter(|level| *level > 0),
        rank_tier: rank.tier,
        rank_name: if rank.tier > 0 {
            tier.name
        } else {
            String::new()
        },
        rank_icon: if rank.tier > 0 {
            tier.icon
        } else {
            String::new()
        },
        rank_color: tier.color,
        peak_name: assets.tier(rank.peak).name,
        rr: rank.rr_known.then_some(rank.rr),
        rr_delta: (rank.delta_known && rank.delta != 0).then_some(rank.delta),
        wins: rank.wins,
        kd: recent.kd(),
        win_rate: recent.win_rate(),
        hs_pct: recent.hs_pct(),
        sample: recent.matches,
        rr_history: history,
        recent_matches: rows,
        agents: agent_rollup(details, assets),
        maps: map_rollup(details, assets),
        updated_at: now,
        is_self: false,
    }
}

/// Groups matches by agent, most played first.
fn agent_rollup(details: &[MatchDetail], assets: &Assets) -> Vec<AgentStat> {
    let mut groups: BTreeMap<&str, Vec<&MatchDetail>> = BTreeMap::new();
    for detail in details {
        if detail.agent.is_empty() {
            continue;
        }
        groups
            .entry(detail.agent.as_str())
            .or_default()
            .push(detail);
    }
    let mut out: Vec<AgentStat> = groups
        .into_iter()
        .map(|(agent_id, games)| {
            let stats = aggregate_refs(&games);
            let agent = assets.agent(agent_id);
            AgentStat {
                agent_id: agent_id.to_string(),
                name: agent.name,
                icon: agent.icon,
                matches: stats.matches,
                kd: stats.kd(),
                win_rate: stats.win_rate(),
                hs_pct: stats.hs_pct(),
            }
        })
        .collect();
    out.sort_by(|a, b| b.matches.cmp(&a.matches).then_with(|| a.name.cmp(&b.name)));
    out.truncate(ROLLUP);
    out
}

/// Groups matches by map, most played first.
fn map_rollup(details: &[MatchDetail], assets: &Assets) -> Vec<MapStat> {
    let mut groups: BTreeMap<&str, Vec<&MatchDetail>> = BTreeMap::new();
    for detail in details {
        if detail.map_id.is_empty() {
            continue;
        }
        groups
            .entry(detail.map_id.as_str())
            .or_default()
            .push(detail);
    }
    let mut out: Vec<MapStat> = groups
        .into_iter()
        .map(|(map_id, games)| {
            let stats = aggregate_refs(&games);
            let map = assets.map_asset(map_id);
            MapStat {
                map_id: map_id.to_string(),
                name: map.map_or_else(|| assets.map(map_id), |map| map.name.clone()),
                splash: map.map(|map| map.splash.clone()).unwrap_or_default(),
                matches: stats.matches,
                win_rate: stats.win_rate(),
            }
        })
        .collect();
    out.sort_by(|a, b| b.matches.cmp(&a.matches).then_with(|| a.name.cmp(&b.name)));
    out.truncate(ROLLUP);
    out
}

fn aggregate_refs(details: &[&MatchDetail]) -> RecentStats {
    let owned: Vec<MatchDetail> = details.iter().map(|detail| (*detail).clone()).collect();
    stats::aggregate(&owned, MATCHES)
}

/// True when a cached profile is still fresh.
pub fn is_fresh(profile: &PlayerProfile, now: i64) -> bool {
    now.saturating_sub(profile.updated_at) < PROFILE_TTL_SECS
}

/// Fetches a player profile from Riot (or returns a short-lived cached copy).
pub async fn fetch(shared: &Arc<Shared>, puuid: &str) -> Result<PlayerProfile, String> {
    if puuid.is_empty() {
        return Err("no-puuid".to_string());
    }
    {
        let cache = read(&shared.player_profiles);
        if let Some(profile) = cache.get(puuid) {
            if is_fresh(profile, unix_now()) {
                return Ok(profile.clone());
            }
        }
    }
    if shared.mode == "mock" {
        return crate::mock::player_profile(shared, puuid);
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
    let session = read(&shared.auth).session().cloned();
    let own_puuid = session
        .as_ref()
        .map(|session| session.puuid.clone())
        .unwrap_or_else(|| read(&shared.snapshot).self_puuid.clone());
    let auth = RiotAuth::new(&access, &entitlements, &shared.client_version())
        .map_err(|err| err.kind().to_string())?;
    let region = shared.region();

    // A player Riot has no data for (brand-new account, private profile) is a
    // normal answer, not a failure: the page then renders dashes. Only an
    // expired session aborts, because that is the caller's problem to fix.
    let mmr: Value = match shared
        .http
        .pd_get(&region, &endpoints::path::mmr_player(puuid), &auth)
        .await
    {
        Ok(value) => value,
        Err(err) if err.is_unauthorized() => return Err(err.kind().to_string()),
        Err(_) => Value::Null,
    };
    let updates: Value = shared
        .http
        .pd_get(
            &region,
            &endpoints::path::mmr_competitive_updates(puuid, RR_POINTS),
            &auth,
        )
        .await
        .unwrap_or(Value::Null);
    let history: Value = match shared
        .http
        .pd_get(
            &region,
            &endpoints::path::match_history(puuid, MATCHES),
            &auth,
        )
        .await
    {
        Ok(value) => value,
        Err(err) if err.is_unauthorized() => return Err(err.kind().to_string()),
        Err(_) => Value::Null,
    };

    let mut details = Vec::with_capacity(MATCHES);
    for (match_id, _) in stats::parse_match_history(&history).iter().take(MATCHES) {
        match shared
            .http
            .pd_get::<Value>(&region, &endpoints::path::match_details(match_id), &auth)
            .await
        {
            Ok(value) => {
                if let Some(detail) = stats::parse_match_details(&value, puuid) {
                    details.push(detail);
                }
            }
            Err(err) if err.is_unauthorized() => {
                return Err(err.kind().to_string());
            }
            // A single unavailable match is not a failed profile.
            Err(_) => {}
        }
    }

    // Riot IDs are cached per PUUID by the lobby resolver; that is the only
    // place the game API exposes them.
    let cached = shared.cache.get(puuid).unwrap_or_default();
    let (name, tag) = if !cached.name.is_empty() {
        (cached.name.clone(), cached.tag.clone())
    } else if own_puuid == puuid {
        session
            .map(|session| (session.game_name, session.tag_line))
            .unwrap_or_default()
    } else {
        (String::new(), String::new())
    };

    let assets = shared.assets();
    let mut profile = assemble(
        Identity {
            puuid,
            name: &name,
            tag: &tag,
        },
        &mmr,
        &updates,
        &details,
        &assets,
        unix_now(),
    );
    profile.is_self = own_puuid == puuid;
    {
        let mut cache = crate::shared::write(&shared.player_profiles);
        cache.insert(puuid.to_string(), profile.clone());
    }
    Ok(profile)
}

/// Searches the local directory by Riot ID.
///
/// An empty query lists the most recently seen players. The result is bounded
/// so a large cache never sends a huge payload to the webview.
pub fn search(shared: &Arc<Shared>, query: &str, limit: usize) -> Vec<DirectoryEntry> {
    let own = read(&shared.snapshot).self_puuid.clone();
    let needle = query.trim().to_ascii_lowercase();
    let players: Vec<(String, CachedPlayer)> = shared.cache.entries();
    let mut out: Vec<DirectoryEntry> = players
        .into_iter()
        .filter(|(_, entry)| !entry.name.is_empty())
        .filter(|(_, entry)| {
            if needle.is_empty() {
                return true;
            }
            let riot_id = format!("{}#{}", entry.name, entry.tag).to_ascii_lowercase();
            riot_id.contains(&needle) || entry.name.to_ascii_lowercase().contains(&needle)
        })
        .map(|(puuid, entry)| DirectoryEntry {
            is_self: !own.is_empty() && own == puuid,
            puuid,
            name: entry.name,
            tag: entry.tag,
            rank_tier: entry.rank.map_or(0, |rank| rank.tier),
            seen_at: entry.updated_at,
        })
        .collect();
    out.sort_by(|a, b| {
        b.is_self
            .cmp(&a.is_self)
            .then_with(|| b.seen_at.cmp(&a.seen_at))
            .then_with(|| a.name.cmp(&b.name))
    });
    out.truncate(limit.clamp(1, 50));
    out
}

/// Mode label for a queue id, used by rows built outside a lobby payload.
pub fn mode_name(queue: &str) -> String {
    modes::registry_spec(queue)
        .map(|spec| spec.name.to_string())
        .unwrap_or_else(|| queue.to_string())
}

/// K/D helper shared by roll-ups and tests.
pub fn kd(kills: u32, deaths: u32) -> f64 {
    if deaths == 0 {
        return f64::from(kills);
    }
    round_one(f64::from(kills) / f64::from(deaths))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{parse_agents, parse_maps, parse_tiers, Assets};
    use crate::stats::Outcome;

    const AGENTS: &str = r#"{"data":[
      {"uuid":"add6443a-41bd-e414-f6ad-e58d267f4e95","displayName":"Jett","displayIconSmall":"jett.png"},
      {"uuid":"773f0c78-4486-752b-68ef-4585d7f4b848","displayName":"Tejo","displayIconSmall":"tejo.png"}
    ]}"#;

    const MAPS: &str = r#"{"data":[
      {"uuid":"7eaecc1b-4337-bbf6-6ab9-04b8f06b3319","displayName":"Ascent",
       "mapUrl":"/Game/Maps/Ascent/Ascent","splash":"ascent.png"},
      {"uuid":"6f5f59c6-4c1a-11ec-9f5b-8ce6c9b0f6e0","displayName":"Jam",
       "mapUrl":"/Game/Maps/Jam/Jam","splash":"jam.png"}
    ]}"#;

    const TIERS: &str = r#"{"data":[{"uuid":"x","tiers":[
      {"tier":0,"tierName":"UNRANKED","color":"5a5a5a"},
      {"tier":9,"tierName":"SILVER 3","color":"8a6a3d","largeIcon":"silver.png"}
    ]}]}"#;

    const MMR: &str = r#"{"AccountLevel":87,
      "LatestCompetitiveUpdate":{"TierAfterUpdate":9,"QueueID":"competitive",
        "RankedRatingAfterUpdate":92,"RankedRatingEarned":-8}}"#;

    const UPDATES: &str = r#"{"Matches":[
      {"MatchID":"m1","QueueID":"competitive","TierAfterUpdate":9,"RankedRatingAfterUpdate":92,"RankedRatingEarned":-8,"MatchStartTime":1700000000000},
      {"MatchID":"m2","QueueID":"abilitydraftarena","TierAfterUpdate":0,"RankedRatingAfterUpdate":0,"RankedRatingEarned":0}
    ]}"#;

    fn assets() -> Assets {
        Assets {
            agents: parse_agents(&serde_json::from_str(AGENTS).unwrap()),
            maps: parse_maps(&serde_json::from_str(MAPS).unwrap()),
            tiers: parse_tiers(&serde_json::from_str(TIERS).unwrap()),
            ..Assets::default()
        }
    }

    fn detail(id: &str, agent: &str, map: &str, kills: u32, deaths: u32, hs: u32) -> MatchDetail {
        MatchDetail {
            match_id: id.to_string(),
            map_id: map.to_string(),
            queue: "competitive".to_string(),
            mode: "Competitive".to_string(),
            kills,
            deaths,
            assists: 2,
            headshots: hs,
            bodyshots: 10,
            legshots: 0,
            shots_known: true,
            outcome: Outcome::Win,
            agent: agent.to_string(),
            score: "13-9".to_string(),
            ranked: true,
            ..MatchDetail::default()
        }
    }

    #[test]
    fn a_profile_rolls_up_agents_maps_and_filters_non_ranked_rr() {
        let details = vec![
            detail(
                "m1",
                "add6443a-41bd-e414-f6ad-e58d267f4e95",
                "/Game/Maps/Jam/Jam",
                20,
                10,
                5,
            ),
            detail(
                "m2",
                "add6443a-41bd-e414-f6ad-e58d267f4e95",
                "/Game/Maps/Ascent/Ascent",
                10,
                10,
                2,
            ),
            detail(
                "m3",
                "773f0c78-4486-752b-68ef-4585d7f4b848",
                "/Game/Maps/Ascent/Ascent",
                15,
                5,
                4,
            ),
        ];
        let mmr: Value = serde_json::from_str(MMR).unwrap();
        let updates: Value = serde_json::from_str(UPDATES).unwrap();
        let profile = assemble(
            Identity {
                puuid: "p1",
                name: "Kinda",
                tag: "0067",
            },
            &mmr,
            &updates,
            &details,
            &assets(),
            100,
        );

        assert_eq!(profile.rr, Some(92));
        assert_eq!(profile.rr_delta, Some(-8));
        assert_eq!(profile.rank_name, "Silver 3");
        assert_eq!(
            profile.rr_history.len(),
            1,
            "only the ranked update is plotted"
        );
        assert_eq!(profile.rr_history[0].rr, 92);
        assert_eq!(profile.level, Some(87));

        assert_eq!(profile.agents.len(), 2);
        assert_eq!(profile.agents[0].name, "Jett", "most played first");
        assert_eq!(profile.agents[0].matches, 2);
        assert_eq!(profile.agents[0].kd, Some(1.5));
        // Pooled over both matches: 7 headshots out of 27 shots.
        assert_eq!(profile.agents[0].hs_pct, Some(25.9));

        assert_eq!(profile.maps.len(), 2);
        assert_eq!(profile.maps[0].name, "Ascent");
        assert_eq!(profile.maps[0].matches, 2);
        assert_eq!(profile.maps[0].splash, "ascent.png");

        assert_eq!(profile.recent_matches.len(), 3);
        assert_eq!(profile.recent_matches[0].agent, "Jett");
        assert_eq!(profile.recent_matches[0].mode, "Competitive");
        assert_eq!(profile.sample, 3);
        assert_eq!(profile.win_rate, Some(100.0));
    }

    #[test]
    fn a_player_without_public_data_still_produces_a_profile() {
        let profile = assemble(
            Identity {
                puuid: "new",
                ..Identity::default()
            },
            &Value::Null,
            &Value::Null,
            &[],
            &assets(),
            5,
        );
        assert_eq!(profile.rr, None, "no rank means a dash, not 0 RR");
        assert_eq!(profile.rank_name, "");
        assert!(profile.agents.is_empty() && profile.maps.is_empty());
        assert_eq!(profile.kd, None);
        assert_eq!(profile.win_rate, None);
        assert_eq!(profile.sample, 0);
    }

    #[test]
    fn ttl_decides_whether_a_profile_is_refetched() {
        let profile = PlayerProfile {
            updated_at: 1_000,
            ..PlayerProfile::default()
        };
        assert!(is_fresh(&profile, 1_000 + PROFILE_TTL_SECS - 1));
        assert!(!is_fresh(&profile, 1_000 + PROFILE_TTL_SECS));
    }

    #[test]
    fn kd_never_divides_by_zero() {
        assert_eq!(kd(0, 0), 0.0);
        assert_eq!(kd(12, 0), 12.0);
        assert_eq!(kd(12, 8), 1.5);
    }
}
