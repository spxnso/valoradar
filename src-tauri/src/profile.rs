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
use crate::util::{round_one, unix_now};

/// Matches shown in the dashboard history.
const HISTORY_LEN: usize = 10;
/// RR points shown in the graph.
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

    let ids = match shared
        .http
        .pd_get::<Value>(
            &region,
            &endpoints::path::match_history(&puuid, HISTORY_LEN),
            &auth,
        )
        .await
    {
        Ok(value) => stats::parse_match_history(&value),
        Err(err) => {
            eprintln!("valoradar: match history unavailable: {err}");
            Vec::new()
        }
    };

    let mut details: Vec<MatchDetail> = Vec::with_capacity(ids.len());
    for (match_id, _) in ids.iter().take(HISTORY_LEN) {
        let path = endpoints::path::match_details(match_id);
        // Match details are served by the player-data host.
        match shared.http.pd_get::<Value>(&region, &path, &auth).await {
            Ok(value) => {
                if let Some(detail) = stats::parse_match_details(&value, &puuid) {
                    details.push(detail);
                }
            }
            Err(err) => {
                // A single unavailable match must not fail the whole profile.
                if err.is_unauthorized() {
                    return Err(err);
                }
            }
        }
    }

    let recent = stats::aggregate(&details, RECENT_LEN);
    shared.cache.put_recent(&puuid, recent.clone(), unix_now());
    let assets = shared.assets();
    let rows: Vec<MatchRow> = details
        .iter()
        .map(|detail| to_row(detail, &assets, &rr_history))
        .collect();
    let mut graph = rr_history;
    graph.reverse();

    shared.publish_profile(|profile| {
        apply_identity(profile, &puuid, &name, &tag);
        let tier = assets.tier(rank.tier);
        profile.level = rank.level;
        profile.rank_tier = rank.tier;
        profile.rank_name = tier.name;
        profile.rank_icon = tier.icon;
        profile.rank_color = tier.color;
        profile.rr = rank.rr;
        profile.rr_delta = rank.delta;
        profile.peak_name = assets.tier(rank.peak).name;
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

fn to_row(detail: &MatchDetail, assets: &Assets, rr: &[RrPoint]) -> MatchRow {
    let point = rr.iter().find(|point| point.match_id == detail.match_id);
    let agent = assets.agent(&detail.agent);
    let shots = detail.headshots + detail.bodyshots + detail.legshots;
    MatchRow {
        match_id: detail.match_id.clone(),
        map: assets.map(&detail.map_id),
        queue: detail.queue.clone(),
        agent: agent.name,
        agent_icon: agent.icon,
        won: detail.won,
        kills: detail.kills,
        deaths: detail.deaths,
        assists: detail.assists,
        kd: detail.kd(),
        hs_pct: if shots == 0 {
            0.0
        } else {
            round_one(f64::from(detail.headshots) * 100.0 / f64::from(shots))
        },
        score: detail.score.clone(),
        started_at: detail.started_at,
        rr_delta: point.map_or(0, |point| point.delta),
        rank_tier: point.map_or(0, |point| point.tier),
    }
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
            kills: 20,
            deaths: 10,
            assists: 4,
            headshots: 8,
            bodyshots: 24,
            legshots: 8,
            won,
            score: "13-7".to_string(),
            ..MatchDetail::default()
        }
    }

    #[test]
    fn rows_merge_rr_history_and_asset_names() {
        let mut assets = Assets::default();
        assets.maps.insert("map".to_string(), "Ascent".to_string());
        let rr = vec![RrPoint {
            match_id: "m1".to_string(),
            tier: 16,
            rr: 42,
            delta: 15,
            at: 100,
        }];
        let row = to_row(&detail("m1", true), &assets, &rr);
        assert_eq!(row.map, "Ascent");
        assert_eq!(row.rr_delta, 15);
        assert_eq!(row.rank_tier, 16);
        assert_eq!(row.kd, 2.0);
        assert_eq!(row.hs_pct, 20.0);
        assert!(row.won);

        let unmatched = to_row(&detail("m2", false), &assets, &rr);
        assert_eq!(unmatched.rr_delta, 0);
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
        assert_eq!(stats.kd(), 2.0);
        assert_eq!(stats.win_rate(), 50.0);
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
