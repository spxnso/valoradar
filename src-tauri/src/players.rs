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
    /// Most successful weapons (empty for a provider-backed profile, whose
    /// source does not break kills down per weapon).
    pub weapons: Vec<WeaponStat>,
    /// Player card avatar URL.
    pub card: String,
    /// Player card hero art.
    pub card_wide: String,
    /// Peak tier index.
    pub peak_tier: i64,
    /// Peak badge URL.
    pub peak_icon: String,
    /// Peak badge colour.
    pub peak_color: String,
    /// `riot` (own data, read-only game API) or `community` (user-keyed API).
    pub source: String,
    /// Region the profile was read from.
    pub region: String,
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

/// Per-weapon roll-up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WeaponStat {
    /// Weapon uuid.
    pub weapon_id: String,
    /// Display name.
    pub name: String,
    /// Kill-feed icon.
    pub icon: String,
    /// Kills with this weapon.
    pub kills: u32,
    /// Share of the player's kills, 0-100.
    pub share: f64,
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
        weapons: Vec::new(),
        card: String::new(),
        card_wide: String::new(),
        peak_tier: rank.peak,
        peak_icon: assets.tier(rank.peak).icon,
        peak_color: assets.tier(rank.peak).color,
        source: "riot".to_string(),
        region: String::new(),
        updated_at: now,
        is_self: false,
    }
}

/// Groups matches by agent, most played first.
pub fn agent_rollup(details: &[MatchDetail], assets: &Assets) -> Vec<AgentStat> {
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
pub fn map_rollup(details: &[MatchDetail], assets: &Assets) -> Vec<MapStat> {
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

/// Aggregates a player's weapon kills across stored matches, deadliest first.
///
/// Only the local (Riot) pipeline carries per-kill weapon data, so a profile
/// read from the community API returns an empty list rather than a guess.
pub fn weapon_rollup(records: &[crate::matches::MatchRecord], assets: &Assets) -> Vec<WeaponStat> {
    let mut totals: BTreeMap<String, u32> = BTreeMap::new();
    for record in records {
        for (weapon, kills) in &record.weapons {
            *totals.entry(weapon.clone()).or_default() += kills;
        }
    }
    let all: u32 = totals.values().sum();
    let mut out: Vec<WeaponStat> = totals
        .into_iter()
        .filter_map(|(weapon_id, kills)| {
            let weapon = assets.weapon(&weapon_id);
            if weapon.name.is_empty() {
                return None;
            }
            Some(WeaponStat {
                weapon_id,
                name: weapon.name,
                icon: weapon.icon,
                kills,
                share: if all == 0 {
                    0.0
                } else {
                    round_one(f64::from(kills) * 100.0 / f64::from(all))
                },
            })
        })
        .collect();
    out.sort_by(|a, b| b.kills.cmp(&a.kills).then_with(|| a.name.cmp(&b.name)));
    out.truncate(ROLLUP);
    out
}

/// True when a cached profile is still fresh.
pub fn is_fresh(profile: &PlayerProfile, now: i64) -> bool {
    now.saturating_sub(profile.updated_at) < PROFILE_TTL_SECS
}

/// The requested player's card id from a raw match-details payload. The
/// loadout endpoint only answers for the local player, so a stranger's card
/// is read from their own match rows (`players[].subject`/`playerCard`).
fn match_card(value: &Value, puuid: &str) -> Option<String> {
    value
        .get("players")?
        .as_array()?
        .iter()
        .find(|player| player.get("subject").and_then(Value::as_str) == Some(puuid))
        .and_then(|player| player.get("playerCard")?.as_str())
        .filter(|card| !card.is_empty())
        .map(str::to_owned)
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
    let mut card_id = String::new();
    for (match_id, _) in stats::parse_match_history(&history).iter().take(MATCHES) {
        match shared
            .http
            .pd_get::<Value>(&region, &endpoints::path::match_details(match_id), &auth)
            .await
        {
            Ok(value) => {
                // A stranger's card rides in their own match rows; the newest
                // match with a real one wins.
                if card_id.is_empty() {
                    card_id = match_card(&value, puuid).unwrap_or_default();
                }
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
    profile.region = region.clone();
    if profile.is_self {
        // The local player's card comes from the loadout endpoint.
        let own = shared.profile();
        profile.card = own.card_small;
        profile.card_wide = own.card;
    } else if !card_id.is_empty() {
        // The loadout endpoint only answers for the local player, so a
        // stranger's card is resolved from their own match rows; without one
        // the hero keeps its letter fallback.
        let card = assets.card(&card_id);
        profile.card = card.small;
        profile.card_wide = card.wide;
    }
    {
        let mut cache = crate::shared::write(&shared.player_profiles);
        cache.insert(puuid.to_string(), profile.clone());
    }
    Ok(profile)
}

/// Reads one document from the community stats API, cache first.
///
/// Every failure is a stable code string the UI can explain: `no-key` (search
/// disabled), `not-found` (wrong region or no such player), `bad-key`,
/// `rate-limited`, `transport`.
pub async fn document(
    shared: &Arc<Shared>,
    doc: crate::henrik::Doc,
    region: &str,
    name: &str,
    tag: &str,
) -> Result<Value, String> {
    if let Some(value) = shared.henrik_cached(doc, region, name, tag) {
        return Ok(value);
    }
    // Both modes honour the key gate, so `--mock` shows the same "no key" state
    // a real install gets before the user pastes one in.
    let key = shared.henrik_key();
    if key.is_empty() {
        return Err("no-key".to_string());
    }
    if shared.mode == "mock" {
        let provider = crate::mock::MockProvider;
        let value = crate::henrik::call(&provider, doc, region, name, tag)
            .await
            .map_err(|error| error.code().to_string())?;
        shared.henrik_store(doc, region, name, tag, value.clone());
        return Ok(value);
    }
    let provider = crate::henrik::Henrik::new(&shared.http, &key);
    let value = crate::henrik::call(&provider, doc, region, name, tag)
        .await
        .map_err(|error| error.code().to_string())?;
    shared.henrik_store(doc, region, name, tag, value.clone());
    Ok(value)
}

/// Global lookup by Riot ID, scoped to a region.
///
/// A Riot ID is not unique across regions, so the region is part of the query
/// and the answer carries it back. When the resolved account is the local
/// player, the richer local pipeline answers instead of the third party.
pub async fn fetch_external(
    shared: &Arc<Shared>,
    region: &str,
    name: &str,
    tag: &str,
) -> Result<PlayerProfile, String> {
    let name = name.trim();
    let tag = tag.trim().trim_start_matches('#').trim();
    if name.is_empty() || tag.is_empty() {
        return Err("no-riot-id".to_string());
    }
    let region = if crate::endpoints::is_known_region(region) {
        region.to_ascii_lowercase()
    } else {
        shared.region()
    };

    let account_doc = document(shared, crate::henrik::Doc::Account, &region, name, tag).await?;
    let account =
        crate::henrik::parse_account(&account_doc).ok_or_else(|| "not-found".to_string())?;

    if !account.puuid.is_empty() && account.puuid == shared.profile().puuid {
        return self_profile(shared);
    }

    let mmr_doc = document(shared, crate::henrik::Doc::Mmr, &region, name, tag)
        .await
        .unwrap_or(Value::Null);
    let rank = crate::henrik::parse_rank(&mmr_doc).unwrap_or_default();
    // A brand-new account has no stored matches; that is an empty list, not an
    // error, so the page renders its empty states instead of a failure.
    let matches_doc = document(shared, crate::henrik::Doc::Matches, &region, name, tag)
        .await
        .unwrap_or(Value::Null);
    let stored = crate::henrik::parse_stored_matches(&matches_doc);

    let assets = shared.assets();
    let tier_asset = assets.tier(rank.tier);
    let peak_tier = rank.peak.max(rank.tier);
    let peak_asset = assets.tier(peak_tier);
    let rows: Vec<MatchRow> = stored
        .iter()
        .map(|entry| external_row(entry, &assets))
        .collect();
    let mut recent = RecentStats::default();
    for entry in &stored {
        recent.matches += 1;
        match entry.outcome {
            crate::stats::Outcome::Win => recent.wins += 1,
            crate::stats::Outcome::Loss => recent.losses += 1,
            crate::stats::Outcome::None => {}
        }
        recent.kills += entry.kills;
        recent.deaths += entry.deaths;
        recent.assists += entry.assists;
        recent.headshots += entry.headshots;
        recent.bodyshots += entry.bodyshots;
        recent.legshots += entry.legshots;
    }

    let details: Vec<MatchDetail> = stored.iter().map(external_detail).collect();
    let card = assets.card(&account.card);
    Ok(PlayerProfile {
        puuid: account.puuid,
        name: if account.name.is_empty() {
            name.to_string()
        } else {
            account.name
        },
        tag: if account.tag.is_empty() {
            tag.to_string()
        } else {
            account.tag
        },
        level: Some(account.level).filter(|level| *level > 0),
        rank_tier: rank.tier,
        rank_name: if rank.tier > 0 {
            tier_asset.name
        } else {
            String::new()
        },
        rank_icon: if rank.tier > 0 {
            tier_asset.icon
        } else {
            String::new()
        },
        rank_color: tier_asset.color,
        peak_name: peak_asset.name,
        peak_tier,
        peak_icon: peak_asset.icon,
        peak_color: peak_asset.color,
        rr: rank.rr_known.then_some(rank.rr),
        rr_delta: (rank.delta_known && rank.delta != 0).then_some(rank.delta),
        wins: rank.wins,
        kd: recent.kd(),
        win_rate: recent.win_rate(),
        hs_pct: recent.hs_pct(),
        sample: recent.matches,
        rr_history: Vec::new(),
        recent_matches: rows,
        agents: agent_rollup(&details, &assets),
        maps: map_rollup(&details, &assets),
        weapons: Vec::new(),
        card: card.small,
        card_wide: card.wide,
        source: "community".to_string(),
        region,
        updated_at: unix_now(),
        is_self: false,
    })
}

/// The local player's own profile, reshaped for the shared player page.
pub fn self_profile(shared: &Arc<Shared>) -> Result<PlayerProfile, String> {
    let profile = shared.profile();
    if profile.puuid.is_empty() {
        return Err("no-session".to_string());
    }
    Ok(PlayerProfile {
        puuid: profile.puuid,
        name: profile.name,
        tag: profile.tag,
        level: profile.level,
        rank_tier: profile.rank_tier,
        rank_name: profile.rank_name,
        rank_icon: profile.rank_icon,
        rank_color: profile.rank_color,
        peak_name: profile.peak_name,
        peak_tier: profile.peak_tier,
        peak_icon: profile.peak_icon,
        peak_color: profile.peak_color,
        rr: profile.rr,
        rr_delta: profile.rr_delta,
        wins: profile.wins,
        kd: profile.kd,
        win_rate: profile.win_rate,
        hs_pct: profile.hs_pct,
        sample: profile.matches.len() as u32,
        rr_history: profile.rr_history,
        recent_matches: profile.matches,
        agents: profile.agents,
        maps: profile.maps,
        weapons: profile.weapons,
        card: profile.card_small,
        card_wide: profile.card,
        source: "riot".to_string(),
        region: shared.region(),
        updated_at: profile.updated_at,
        is_self: true,
    })
}

/// One row of an external match list.
fn external_row(entry: &crate::henrik::StoredMatch, assets: &Assets) -> MatchRow {
    let agent = assets.agent(&entry.agent_id);
    let map = assets.map_asset(&entry.map);
    let detail = external_detail(entry);
    MatchRow {
        match_id: entry.id.clone(),
        map_id: entry.map.clone(),
        map: map.map_or_else(|| entry.map.clone(), |map| map.name.clone()),
        map_splash: map.map(|map| map.splash.clone()).unwrap_or_default(),
        queue: entry.queue.clone(),
        mode: if entry.mode.is_empty() {
            entry.queue.clone()
        } else {
            entry.mode.clone()
        },
        agent_id: entry.agent_id.clone(),
        agent: if agent.name.is_empty() {
            entry.agent.clone()
        } else {
            agent.name
        },
        agent_icon: agent.icon,
        outcome: entry.outcome.label().to_string(),
        kills: entry.kills,
        deaths: entry.deaths,
        assists: entry.assists,
        kd: detail.kd(),
        hs_pct: detail.hs_pct(),
        score: entry.score.clone(),
        started_at: entry.started_at,
        rr_delta: None,
        rank_tier: 0,
        // The community API carries no per-kill weapon data.
        weapons: std::collections::BTreeMap::new(),
    }
}

/// Shapes an external match as the internal detail, so the roll-ups and the
/// K/D, win-rate and HS% headers are computed by exactly one implementation.
fn external_detail(entry: &crate::henrik::StoredMatch) -> MatchDetail {
    MatchDetail {
        match_id: entry.id.clone(),
        map_id: entry.map.clone(),
        queue: entry.queue.clone(),
        mode: entry.mode.clone(),
        started_at: entry.started_at,
        kills: entry.kills,
        deaths: entry.deaths,
        assists: entry.assists,
        headshots: entry.headshots,
        bodyshots: entry.bodyshots,
        legshots: entry.legshots,
        shots_known: entry.shots_known,
        outcome: entry.outcome,
        rounds_won: 0,
        rounds_lost: 0,
        agent: entry.agent_id.clone(),
        score: entry.score.clone(),
        ranked: false,
    }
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
    fn weapon_rollup_orders_by_kills_and_shares() {
        let assets = assets();
        let record = |vandal: u32, phantom: u32| crate::matches::MatchRecord {
            weapons: [
                ("a-vandal".to_string(), vandal),
                ("b-phantom".to_string(), phantom),
            ]
            .into_iter()
            .collect(),
            ..crate::matches::MatchRecord::default()
        };
        let records = vec![record(9, 1), record(3, 0)];
        // The stub asset table carries no weapons, so unknown uuids are dropped
        // instead of rendering as a `?` row.
        assert!(weapon_rollup(&records, &assets).is_empty());

        let mut with_weapons = assets;
        with_weapons.weapons.insert(
            "a-vandal".to_string(),
            crate::assets::Weapon {
                uuid: "a-vandal".to_string(),
                name: "Vandal".to_string(),
                icon: "vandal.png".to_string(),
                category: "EEquippableCategory::Rifle".to_string(),
            },
        );
        with_weapons.weapons.insert(
            "b-phantom".to_string(),
            crate::assets::Weapon {
                uuid: "b-phantom".to_string(),
                name: "Phantom".to_string(),
                icon: "phantom.png".to_string(),
                category: "EEquippableCategory::Rifle".to_string(),
            },
        );
        let rollup = weapon_rollup(&records, &with_weapons);
        assert_eq!(rollup.len(), 2);
        assert_eq!(rollup[0].name, "Vandal");
        assert_eq!(rollup[0].kills, 12);
        assert_eq!(rollup[1].name, "Phantom");
        // 12 of 13 kills is 92.3 %; the share is computed, not assumed.
        assert_eq!(rollup[0].share, crate::util::round_one(1200.0 / 13.0));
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

    #[test]
    fn match_card_reads_the_requested_player_only() {
        let value = serde_json::json!({
            "players": [
                {"subject": "abc", "playerCard": "card-1"},
                {"subject": "def", "playerCard": "card-2"}
            ]
        });
        assert_eq!(match_card(&value, "def"), Some("card-2".to_string()));
        assert_eq!(match_card(&value, "abc"), Some("card-1".to_string()));
        // Unknown player, missing players array, wrong shape, empty card.
        assert_eq!(match_card(&value, "zzz"), None);
        assert_eq!(match_card(&serde_json::json!({}), "abc"), None);
        assert_eq!(
            match_card(&serde_json::json!({"players": "nope"}), "abc"),
            None
        );
        assert_eq!(
            match_card(
                &serde_json::json!({"players": [{"subject": "abc", "playerCard": ""}]}),
                "abc"
            ),
            None
        );
        assert_eq!(
            match_card(&serde_json::json!({"players": [{"subject": "abc"}]}), "abc"),
            None
        );
    }
}
