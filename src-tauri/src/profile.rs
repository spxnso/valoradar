//! Own-profile refresh: rank, RR history and recent match history.
//!
//! Runs on startup, after a match ends and whenever the user hits "refresh" in
//! the dashboard - never on a timer. Costs 2 + 1 + N requests, and the frontend
//! only asks for it when its window is visible.

use std::sync::Arc;

use serde_json::Value;

use crate::assets::Assets;
use crate::endpoints;
use crate::error::{Error, Result};
use crate::http::RiotAuth;
use crate::shared::{read, MatchRow, Shared};
use crate::stats::{self, MatchDetail, RrPoint};
use crate::util::json_path;
use crate::util::unix_now;

/// Matches shown in the dashboard history. Details are read through the
/// on-disk match store, so a refresh only pays for matches played since the
/// last one; the first refresh after this grew pays once per older match.
///
/// Riot refuses `endIndex` above 20 on this endpoint (HTTP 400, verified
/// 2026-12-19: 10 and 20 answer, 30 does not) — do not raise this past 20
/// without re-probing (`cargo run --example historyprobe`).
const HISTORY_LEN: usize = 20;
/// Page size the history request falls back to when the wide one is refused,
/// so a future Riot cap change degrades to fewer rows instead of none.
const HISTORY_FALLBACK_LEN: usize = 10;
/// RR points shown in the graph and matched against history rows for the
/// per-match RR delta; kept at the history length so ranked rows do not dash.
const RR_HISTORY_LEN: usize = 20;
/// Matches aggregated into K/D and win rate.
const RECENT_LEN: usize = 5;

/// Refreshes the own profile and publishes it. Never returns a fatal error:
/// failures land in `Profile::error` so the UI can show them.
pub async fn refresh(shared: &Arc<Shared>) -> Result<()> {
    shared.publish_profile(|profile| {
        profile.refreshing = true;
        profile.error.clear();
    });
    let result = refresh_inner(shared).await;
    match &result {
        Ok(()) => {
            shared.publish_profile(|profile| profile.refreshing = false);
        }
        Err(err) => {
            let kind = err.kind().to_string();
            eprintln!("valoradar: profile refresh: {err}");
            shared.publish_profile(|profile| {
                profile.refreshing = false;
                profile.error = kind;
            });
        }
    }
    result
}

/// Own identity + headers needed for a profile refresh.
struct Credentials {
    auth: RiotAuth,
    region: String,
    puuid: String,
    name: String,
    tag: String,
}

fn build_auth(shared: &Arc<Shared>) -> Result<Credentials> {
    let session = read(&shared.auth).session().cloned();
    let (access, entitlements) = {
        let auth = read(&shared.auth);
        (
            auth.tokens().access.clone(),
            auth.tokens().entitlements.clone(),
        )
    };
    if access.is_empty() || entitlements.is_empty() {
        return Err(Error::NoSession);
    }
    let puuid = session
        .as_ref()
        .map(|session| session.puuid.clone())
        .unwrap_or_else(|| read(&shared.snapshot).self_puuid.clone());
    let (name, tag) = session
        .map(|session| (session.game_name, session.tag_line))
        .unwrap_or_default();
    Ok(Credentials {
        auth: RiotAuth::new(&access, &entitlements, &shared.client_version())?,
        region: shared.region(),
        puuid,
        name,
        tag,
    })
}

/// One match-history page: the id list Riot returns for `count` rows.
async fn fetch_history(
    shared: &Arc<Shared>,
    region: &str,
    puuid: &str,
    auth: &RiotAuth,
    count: usize,
) -> Result<Vec<(String, i64)>> {
    let value = shared
        .http
        .pd_get::<Value>(region, &endpoints::path::match_history(puuid, count), auth)
        .await?;
    Ok(stats::parse_match_history(&value))
}

async fn refresh_inner(shared: &Arc<Shared>) -> Result<()> {
    let Credentials {
        auth,
        region,
        puuid,
        name,
        tag,
    } = build_auth(shared)?;
    if puuid.is_empty() {
        return Err(Error::NoSession);
    }

    let mmr: Value = shared
        .http
        .pd_get(&region, &endpoints::path::mmr_player(&puuid), &auth)
        .await?;
    let rank = stats::parse_rank(&mmr);
    shared.cache.put_rank(&puuid, rank.clone(), unix_now());

    let rr_history = match shared
        .http
        .pd_get::<Value>(
            &region,
            &endpoints::path::mmr_competitive_updates(&puuid, RR_HISTORY_LEN),
            &auth,
        )
        .await
    {
        Ok(value) => stats::parse_rr_history(&value),
        Err(err) => {
            eprintln!("valoradar: rr history unavailable: {err}");
            Vec::new()
        }
    };

    // Riot caps endIndex on this endpoint; when the wide request is refused,
    // retry once at the long-known page size before giving up on history.
    let ids = match fetch_history(shared, &region, &puuid, &auth, HISTORY_LEN).await {
        Ok(ids) => ids,
        Err(err) => {
            eprintln!("valoradar: match history unavailable at {HISTORY_LEN}: {err}");
            match fetch_history(shared, &region, &puuid, &auth, HISTORY_FALLBACK_LEN).await {
                Ok(ids) => ids,
                Err(err) => {
                    eprintln!("valoradar: match history unavailable: {err}");
                    Vec::new()
                }
            }
        }
    };

    // Incremental: the match store answers for anything already seen, so a
    // refresh only pays for the matches played since the last one.
    let wanted: Vec<String> = ids
        .iter()
        .take(HISTORY_LEN)
        .map(|(match_id, _)| match_id.clone())
        .collect();
    let records = crate::matches::load_many(shared, &wanted).await;
    let details: Vec<MatchDetail> = records
        .iter()
        .filter_map(|record| record.self_row.clone())
        .collect();

    // The current player card changes independently of rank, so it is read from
    // the loadout endpoint; when that is unavailable the card of the newest
    // stored match still gives the hero real art.
    let card_id = match shared
        .http
        .pd_get::<Value>(&region, &endpoints::path::player_loadout(&puuid), &auth)
        .await
    {
        Ok(value) => json_path(&value, &["Identity", "PlayerCardID"])
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        Err(err) => {
            eprintln!("valoradar: player card unavailable: {err}");
            String::new()
        }
    };
    let assets = shared.assets();
    let fallback_card = records
        .iter()
        .flat_map(|record| record.view.teams.iter())
        .flat_map(|team| team.players.iter())
        .find(|player| player.is_self)
        .map(|player| player.card.clone())
        .unwrap_or_default();
    let card = {
        let resolved = assets.card(&card_id);
        if resolved.small.is_empty() && resolved.wide.is_empty() {
            assets.card(&fallback_card)
        } else {
            resolved
        }
    };
    let weapons = crate::players::weapon_rollup(&records, &assets);
    let agents = crate::players::agent_rollup(&details, &assets);
    let maps = crate::players::map_rollup(&details, &assets);

    let recent = stats::aggregate(&details, RECENT_LEN);
    shared.cache.put_recent(&puuid, recent.clone(), unix_now());
    let rows: Vec<MatchRow> = details
        .iter()
        .map(|detail| to_row(detail, &assets, &rr_history))
        .collect();
    let mut graph = rr_history;
    graph.reverse();

    shared.publish_profile(|profile| {
        apply_identity(profile, &puuid, &name, &tag);
        let tier = assets.tier(rank.tier);
        profile.level = Some(rank.level).filter(|level| *level > 0);
        profile.rank_tier = rank.tier;
        profile.rank_name = tier.name;
        profile.rank_icon = tier.icon;
        profile.rank_color = tier.color;
        profile.rr = rank.rr_known.then_some(rank.rr);
        profile.rr_delta = (rank.delta_known && rank.delta != 0).then_some(rank.delta);
        profile.peak_name = assets.tier(rank.peak).name;
        profile.peak_tier = rank.peak;
        profile.peak_icon = assets.tier(rank.peak).icon;
        profile.peak_color = assets.tier(rank.peak).color;
        profile.card = card.wide.clone();
        profile.card_small = card.small.clone();
        profile.agents = agents.clone();
        profile.maps = maps.clone();
        profile.weapons = weapons.clone();
        profile.wins = rank.wins;
        profile.kd = recent.kd();
        profile.win_rate = recent.win_rate();
        profile.hs_pct = recent.hs_pct();
        profile.updated_at = unix_now();
        profile.rr_history = graph;
        profile.matches = rows;
        profile.error.clear();
    });
    // Own rank is now cached; refresh the overlay row that shows it.
    shared.rebuild_roster();
    Ok(())
}

fn apply_identity(profile: &mut crate::shared::Profile, puuid: &str, name: &str, tag: &str) {
    if profile.puuid.is_empty() {
        profile.puuid = puuid.to_string();
    }
    if !name.is_empty() {
        profile.name = name.to_string();
        profile.tag = tag.to_string();
    }
}

/// Builds one dashboard row. Names come from [`crate::gamedata`], so a blueprint
/// path (`/Game/Maps/Jam/Jam`) resolves to `Jam` instead of `Unknown`.
fn to_row(detail: &MatchDetail, assets: &Assets, rr: &[RrPoint]) -> MatchRow {
    let point = rr.iter().find(|point| point.match_id == detail.match_id);
    let agent = assets.agent(&detail.agent);
    let map = assets.map_asset(&detail.map_id);
    MatchRow {
        match_id: detail.match_id.clone(),
        map_id: detail.map_id.clone(),
        map: map.map_or_else(|| assets.map(&detail.map_id), |map| map.name.clone()),
        map_splash: map.map(|map| map.splash.clone()).unwrap_or_default(),
        queue: detail.queue.clone(),
        mode: detail.mode.clone(),
        agent_id: detail.agent.clone(),
        agent: agent.name,
        agent_icon: agent.icon,
        outcome: detail.outcome.label().to_string(),
        kills: detail.kills,
        deaths: detail.deaths,
        assists: detail.assists,
        kd: detail.kd(),
        hs_pct: detail.hs_pct(),
        score: detail.score.clone(),
        started_at: detail.started_at,
        // An unranked match has no RR change; `None` renders as a dash.
        rr_delta: point.map(|point| point.delta),
        rank_tier: point.map_or(0, |point| point.tier),
    }
}

/// Public row builder used by [`crate::players`] for other players' pages.
pub fn row_for(detail: &MatchDetail, assets: &Assets, rr: &[RrPoint]) -> MatchRow {
    to_row(detail, assets, rr)
}

/// Re-resolves names, portraits and splashes from the current asset cache.
///
/// Assets are fetched once at startup and can finish *after* the first profile
/// refresh. Rather than re-fetching the profile (network) or leaving the rows
/// stuck on "unknown", the rows keep their raw ids and are re-mapped here the
/// moment assets arrive.
pub fn remap(profile: &mut crate::shared::Profile, assets: &Assets) {
    for row in &mut profile.matches {
        let agent = assets.agent(&row.agent_id);
        row.agent = agent.name;
        row.agent_icon = agent.icon;
        if let Some(map) = assets.map_asset(&row.map_id) {
            row.map = map.name.clone();
            row.map_splash = map.splash.clone();
        }
    }
    if !profile.rank_icon.is_empty() {
        return;
    }
    let tier = assets.tier(profile.rank_tier);
    if tier.icon.is_empty() {
        return;
    }
    profile.rank_icon = tier.icon;
    profile.rank_color = tier.color;
    profile.peak_name = assets.tier(profile.rank_tier).name;
}

/// Sets the profile error without touching anything else (mock mode and tests).
pub fn set_error(shared: &Arc<Shared>, error: &str) {
    let error = error.to_string();
    shared.publish_profile(|profile| profile.error = error);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::RecentStats;

    fn detail(id: &str, won: bool) -> MatchDetail {
        MatchDetail {
            match_id: id.to_string(),
            map_id: "map".to_string(),
            queue: "competitive".to_string(),
            mode: "Competitive".to_string(),
            kills: 20,
            deaths: 10,
            assists: 4,
            headshots: 8,
            bodyshots: 24,
            legshots: 8,
            shots_known: true,
            outcome: if won {
                crate::stats::Outcome::Win
            } else {
                crate::stats::Outcome::Loss
            },
            score: "13-7".to_string(),
            ranked: true,
            ..MatchDetail::default()
        }
    }

    #[test]
    fn rows_merge_rr_history_and_asset_names() {
        let mut assets = Assets::default();
        assets.maps.insert(
            "map".to_string(),
            crate::assets::MapAsset {
                uuid: "map".to_string(),
                name: "Ascent".to_string(),
                splash: String::new(),
                key: "ascent".to_string(),
            },
        );
        let rr = vec![RrPoint {
            match_id: "m1".to_string(),
            tier: 16,
            rr: 42,
            delta: 15,
            at: 100,
            queue: "competitive".to_string(),
        }];
        let row = to_row(&detail("m1", true), &assets, &rr);
        assert_eq!(row.map, "Ascent");
        assert_eq!(row.rr_delta, Some(15));
        assert_eq!(row.rank_tier, 16);
        assert_eq!(row.kd, 2.0);
        assert_eq!(row.hs_pct, Some(20.0));
        assert_eq!(row.outcome, "win");

        let unmatched = to_row(&detail("m2", false), &assets, &rr);
        assert_eq!(unmatched.rr_delta, None);
        assert_eq!(unmatched.rank_tier, 0);
        assert_eq!(
            unmatched.map, "Ascent",
            "map name does not need an RR point"
        );
    }

    #[test]
    fn recent_aggregate_is_built_from_details() {
        let stats: RecentStats = stats::aggregate(&[detail("a", true), detail("b", false)], 5);
        assert_eq!(stats.matches, 2);
        assert_eq!(stats.wins, 1);
        assert_eq!(stats.kd(), Some(2.0));
        assert_eq!(stats.win_rate(), Some(50.0));
    }

    #[test]
    fn identity_is_only_overwritten_with_real_names() {
        let mut profile = crate::shared::Profile::default();
        apply_identity(&mut profile, "puuid", "", "");
        assert_eq!(profile.puuid, "puuid");
        assert!(profile.name.is_empty());
        apply_identity(&mut profile, "puuid", "Name", "EUW");
        assert_eq!(profile.name, "Name");
        assert_eq!(profile.tag, "EUW");
    }
}
