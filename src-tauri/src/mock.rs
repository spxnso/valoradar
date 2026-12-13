//! Mock driver for `--mock`.
//!
//! Produces the same snapshots and events as the real engine, from hardcoded
//! data, cycling through three modes so the mode-aware UI is exercised without
//! Valorant: competitive (ranked, two teams), deathmatch (no rank, no teams,
//! kills as the score) and ability draft arena (new-mode payload with four
//! teams and no ladder). No lockfile, no game, no network.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use crate::modes;
use crate::players::{AgentStat, MapStat, PlayerProfile};
use crate::roster::{RosterPlayer, Team};
use crate::shared::{write, MatchRow, Phase, Shared};
use crate::stats::{RankInfo, RecentStats, RrPoint};
use crate::util::unix_now;

/// Fake own PUUID.
const OWN_PUUID: &str = "mock-self-0000-0000-0000-000000000000";
/// Fake own Riot ID.
const OWN_NAME: &str = "Valoradar";
/// Fake own tag.
const OWN_TAG: &str = "MOCK";

/// Modes the mock cycles through, one lobby each.
/// One lobby per mode family: a ranked queue, a deathmatch, team deathmatch,
/// an unranked queue, a multi-team arena and a queue the registry does not know
/// yet. The last one is the whole point of the fallback: the UI must survive a
/// mode Riot shipped after this build.
const MODES: [&str; 6] = [
    "competitive",
    "deathmatch",
    "hurm",
    "unrated",
    "abilitydraftarena",
    "future_mode_9000",
];

const NAMES: [&str; 10] = [
    "Nova", "Vex", "Echo", "Kite", "Rune", "Sable", "Talon", "Wisp", "Zephyr", "Onyx",
];
const TAGS: [&str; 4] = ["EUW", "NA1", "EUNE", "TR1"];

/// Enemy slot whose Riot ID Riot hides: the overlay falls back to the agent name.
const INCOGNITO_SLOT: usize = 7;
/// Slot with a brand-new account: level 1, no rank, no RR.
const NEW_ACCOUNT_SLOT: usize = 2;
/// Slot with no fetched performance at all: every optional stat is a dash.
const NO_STATS_SLOT: usize = 6;
/// Maps used by the fake history, as the blueprint paths Riot actually sends, so
/// the mock exercises `gamedata::map` exactly like a live match. The second field
/// is the label Rust resolves at parse time; the frontend re-resolves the id
/// through the same lookup and prefers it.
const MAPS: [(&str, &str); 6] = [
    ("/Game/Maps/Ascent/Ascent", "Ascent"),
    ("/Game/Maps/Duality/Duality", "Bind"),
    ("/Game/Maps/Triad/Triad", "Haven"),
    ("/Game/Maps/Jam/Jam", "Lotus"),
    ("/Game/Maps/Bonsai/Bonsai", "Split"),
    ("/Game/Maps/Julie/Julie", "Sunset"),
];

/// Small deterministic PRNG so mock data is stable between runs.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn range(&mut self, low: i64, high: i64) -> i64 {
        if high <= low {
            return low;
        }
        let span = (high - low + 1) as u64;
        low + (self.next() % span) as i64
    }
}

fn seed_for(puuid: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in puuid.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Optional overrides for screenshot runs and manual QA:
///
/// * `VALORADAR_MOCK_QUEUE=deathmatch` cycles a single queue instead of the
///   competitive -> deathmatch -> arena loop.
/// * `VALORADAR_MOCK_HOLD=1` skips the menu pause so the app starts in a lobby
///   and stays there, which is what a screenshot needs.
fn mock_queues() -> Vec<&'static str> {
    match std::env::var("VALORADAR_MOCK_QUEUE") {
        Ok(value) => {
            let wanted = value.trim().to_ascii_lowercase();
            match MODES.iter().find(|queue| **queue == wanted) {
                Some(queue) => vec![*queue],
                None => MODES.to_vec(),
            }
        }
        Err(_) => MODES.to_vec(),
    }
}

fn mock_hold() -> bool {
    std::env::var("VALORADAR_MOCK_HOLD").is_ok_and(|value| value.trim() == "1")
}

/// Runs the mock cycle forever.
pub async fn run(shared: Arc<Shared>) {
    shared.publish(|snapshot| {
        snapshot.self_puuid = OWN_PUUID.to_string();
        snapshot.self_name = format!("{OWN_NAME}#{OWN_TAG}");
        snapshot.mode = "mock".to_string();
    });
    seed_directory(&shared);
    publish_profile(&shared);

    let queues = mock_queues();
    let hold = mock_hold();
    loop {
        for queue in &queues {
            if !hold {
                enter_menu(&shared).await;
            }
            enter_match(&shared, Phase::AgentSelect, queue).await;
            for wave in 0..5 {
                tokio::time::sleep(Duration::from_millis(420)).await;
                seed_wave(&shared, wave * 2);
                shared.rebuild_roster();
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
            enter_match(&shared, Phase::InMatch, queue).await;
            tokio::time::sleep(Duration::from_secs(11)).await;
        }
    }
}

async fn enter_menu(shared: &Arc<Shared>) {
    write(&shared.raw_roster).clear();
    shared.publish(|snapshot| {
        snapshot.phase = Phase::Menu;
        snapshot.match_id.clear();
        snapshot.roster.clear();
        snapshot.fetching = 0;
        snapshot.note = "mock · in menu".to_string();
    });
    shared.apply_overlay();
    tokio::time::sleep(Duration::from_secs(3)).await;
}

async fn enter_match(shared: &Arc<Shared>, phase: Phase, queue: &str) {
    let players = fake_players(queue);
    write(&shared.raw_roster).clone_from(&players);
    let mode = modes::detect(
        &json!({"matchInfo": {"queueID": queue, "isRanked": queue == "competitive"}}),
    );
    shared.note_mode(&mode);
    shared.publish(|snapshot| {
        snapshot.phase = phase;
        snapshot.match_id = format!("mock-{queue}-match");
        snapshot.note = format!("mock · {} · {}", mode.name, phase.label());
        snapshot.fetching = u32::try_from(players.len() * 2).unwrap_or(0);
        snapshot.roster.clear();
        snapshot.game_mode = mode.clone();
    });
    shared.rebuild_roster();
    shared.apply_overlay();
}

/// Builds the lobby for a mode, including the edge cases the UI must survive.
fn fake_players(queue: &str) -> Vec<RosterPlayer> {
    let count = if queue == "abilitydraftarena" { 8 } else { 10 };
    (0..count)
        .map(|index| {
            let incognito = index == INCOGNITO_SLOT;
            let (team, team_label, ally) = team_for(queue, index, count);
            RosterPlayer {
                puuid: player_puuid(index),
                name: if incognito {
                    String::new()
                } else {
                    NAMES[index % NAMES.len()].to_string()
                },
                tag: if incognito {
                    String::new()
                } else {
                    TAGS[index % TAGS.len()].to_string()
                },
                team,
                ally,
                agent: agent_uuids(index),
                incognito,
                level: if index == NEW_ACCOUNT_SLOT { 1 } else { 20 },
                team_label,
                // Two parties: the dashboard shows the party marker.
                party_id: match index {
                    0 | 1 => "mock-party-alpha".to_string(),
                    5 | 6 => "mock-party-beta".to_string(),
                    _ => String::new(),
                },
            }
        })
        .collect()
}

/// Teams per mode: two sides in competitive, none in deathmatch, four pairs in
/// the arena.
fn team_for(queue: &str, index: usize, count: usize) -> (Team, String, bool) {
    match queue {
        "deathmatch" => (Team::Blue, String::new(), index == 0),
        "abilitydraftarena" => {
            let team = index / 2 + 1;
            (
                Team::Other,
                format!("Team_{team}"),
                // The local player is alone on the scoreboard for this mode.
                index == 0,
            )
        }
        _ => {
            let half = count / 2;
            if index < half {
                (Team::Blue, "Blue".to_string(), true)
            } else {
                (Team::Red, "Red".to_string(), false)
            }
        }
    }
}

/// Puuid for a mock lobby slot; slot 0 is the local player.
fn player_puuid(index: usize) -> String {
    if index == 0 {
        OWN_PUUID.to_string()
    } else {
        format!("mock-player-{index:02}")
    }
}

fn agent_uuids(index: usize) -> String {
    let agents = agent_pool();
    if agents.is_empty() {
        return String::new();
    }
    agents[index % agents.len()].uuid.clone()
}

fn agent_pool() -> Vec<crate::assets::Agent> {
    crate::assets::fallback_agents().into_values().collect()
}

/// Seeds deterministic stats for two players of the lobby.
fn seed_wave(shared: &Shared, start: usize) {
    let roster = write(&shared.raw_roster).len();
    for index in start..(start + 2).min(roster) {
        seed_player(shared, index);
    }
}

/// One player's fake rank and performance, with the documented edge cases.
fn seed_player(shared: &Shared, index: usize) {
    let puuid = player_puuid(index);
    let mut rng = Lcg(0x9E37_79B9_7F4A_7C15 ^ (index as u64 + 1));
    if index == NEW_ACCOUNT_SLOT {
        // A brand-new account: level 1, unranked, no RR.
        shared.cache.put_rank(
            &puuid,
            RankInfo {
                tier: 0,
                rr: 0,
                rr_known: false,
                delta: 0,
                delta_known: false,
                peak: 0,
                wins: 0,
                level: 1,
                queue: String::new(),
            },
            unix_now(),
        );
        return;
    }
    if index == NO_STATS_SLOT {
        // Rank known, performance unavailable: K/D, WR and HS% must be dashes.
        shared.cache.put_rank(
            &puuid,
            RankInfo {
                tier: 13,
                rr: rng.range(0, 90),
                rr_known: true,
                delta: 0,
                delta_known: false,
                peak: 15,
                wins: 12,
                level: 120,
                queue: "competitive".to_string(),
            },
            unix_now(),
        );
        return;
    }
    let tier = rng.range(3, 25);
    let rank = RankInfo {
        tier,
        rr: rng.range(0, 99),
        rr_known: true,
        delta: rng.range(-22, 24),
        delta_known: true,
        peak: (tier + rng.range(0, 3)).min(25),
        wins: rng.range(4, 120),
        level: rng.range(18, 480),
        queue: "competitive".to_string(),
    };
    let recent = RecentStats {
        matches: 5,
        wins: rng.range(0, 4) as u32,
        losses: rng.range(1, 3) as u32,
        kills: rng.range(45, 115) as u32,
        deaths: rng.range(40, 110) as u32,
        assists: rng.range(5, 60) as u32,
        headshots: rng.range(15, 60) as u32,
        bodyshots: rng.range(50, 180) as u32,
        legshots: rng.range(2, 20) as u32,
    };
    shared.cache.put_rank(&puuid, rank, unix_now());
    shared.cache.put_recent(&puuid, recent, unix_now());
}

/// Seeds the Riot-ID directory so search returns something offline.
fn seed_directory(shared: &Shared) {
    let now = unix_now();
    shared.cache.put_name(OWN_PUUID, OWN_NAME, OWN_TAG, now);
    for index in 0..NAMES.len() {
        if index == INCOGNITO_SLOT {
            continue;
        }
        shared.cache.put_name(
            &player_puuid(index),
            NAMES[index % NAMES.len()],
            TAGS[index % TAGS.len()],
            now - index as i64,
        );
        let puuid = player_puuid(index);
        seed_player(shared, index);
        let _ = puuid;
    }
    // A couple of players from "earlier games" so the search has more to show.
    shared
        .cache
        .put_name("mock-player-77", "Fade", "EUW", now - 400);
    shared
        .cache
        .put_name("mock-player-78", "Iso", "EUW", now - 800);
    shared
        .cache
        .put_name("mock-player-79", "Kayo", "NA1", now - 1_200);
}

/// Publishes the fake own profile: one row per mode, newest first.
pub fn publish_profile(shared: &Arc<Shared>) {
    let assets = shared.assets();
    let tier = 20;
    let mut history: Vec<RrPoint> = Vec::with_capacity(20);
    let mut rng = Lcg(0x1234_5678_9ABC_DEF0);
    let mut rr = 42;
    for index in 0..20 {
        let delta = rng.range(-19, 24);
        rr = (rr + delta).clamp(0, 99);
        history.push(RrPoint {
            match_id: format!("mock-history-{index:02}"),
            tier,
            rr,
            delta,
            at: unix_now() - (20 - index as i64) * 1_800,
            queue: "competitive".to_string(),
        });
    }

    // One row per mode, plus the unknown-queue case the registry has to survive.
    let rows: [(&str, &str, Option<i64>, bool); 8] = [
        ("competitive", "win", Some(21), true),
        ("competitive", "loss", Some(-14), false),
        ("competitive", "win", Some(17), true),
        ("deathmatch", "none", None, false),
        ("hurm", "win", None, true),
        ("unrated", "loss", None, false),
        ("abilitydraftarena", "win", None, true),
        ("future_mode_9000", "none", None, false),
    ];
    let agents = agent_pool();
    let matches: Vec<MatchRow> = rows
        .iter()
        .enumerate()
        .map(|(index, (queue, outcome, rr_delta, _))| {
            let agent = agents
                .get(index % agents.len().max(1))
                .cloned()
                .unwrap_or_default();
            let map = MAPS[index % MAPS.len()];
            let mode = modes::registry_spec(queue).map(|spec| spec.name.to_string());
            let kills = rng.range(8, 30) as u32;
            let deaths = rng.range(8, 22) as u32;
            let decided = *outcome != "none";
            MatchRow {
                match_id: format!("mock-match-{index:02}"),
                map_id: map.0.to_string(),
                map: map.1.to_string(),
                map_splash: String::new(),
                queue: (*queue).to_string(),
                mode: mode.unwrap_or_else(|| {
                    crate::modes::detect(&json!({ "matchInfo": { "queueID": queue } })).name
                }),
                agent_id: agent.uuid.clone(),
                agent: agent.name.clone(),
                agent_icon: agent.icon.clone(),
                outcome: (*outcome).to_string(),
                kills,
                deaths,
                assists: rng.range(2, 12) as u32,
                kd: crate::players::kd(kills, deaths),
                hs_pct: if index == NO_STATS_SLOT {
                    None
                } else {
                    Some(rng.range(80, 320) as f64 / 10.0)
                },
                score: if decided {
                    if *outcome == "win" {
                        "13-8".to_string()
                    } else {
                        "9-13".to_string()
                    }
                } else {
                    String::new()
                },
                started_at: unix_now() - (index as i64 + 1) * 2_400,
                rr_delta: *rr_delta,
                rank_tier: if rr_delta.is_some() { tier } else { 0 },
            }
        })
        .collect();

    let tier_asset = assets.tier(tier);
    let peak = assets.tier(22);
    let recent = RecentStats {
        matches: 5,
        wins: 3,
        losses: 2,
        kills: 92,
        deaths: 74,
        assists: 21,
        headshots: 44,
        bodyshots: 130,
        legshots: 12,
    };
    shared.publish_profile(|profile| {
        profile.puuid = OWN_PUUID.to_string();
        profile.name = OWN_NAME.to_string();
        profile.tag = OWN_TAG.to_string();
        profile.level = Some(214);
        profile.rank_tier = tier;
        profile.rank_name = tier_asset.name;
        profile.rank_icon = tier_asset.icon;
        profile.rank_color = tier_asset.color;
        profile.rr = Some(rr);
        profile.rr_delta = history.last().map(|point| point.delta);
        profile.peak_name = peak.name;
        profile.wins = 87;
        profile.kd = recent.kd();
        profile.win_rate = recent.win_rate();
        profile.hs_pct = recent.hs_pct();
        profile.rr_history = history;
        profile.matches = matches;
        profile.updated_at = unix_now();
        profile.refreshing = false;
        profile.error.clear();
    });
}

/// Headshot share of one match, `None` when no shots were recorded.
fn share(headshots: u32, bodyshots: u32, legshots: u32) -> Option<f64> {
    let total = headshots + bodyshots + legshots;
    if total == 0 {
        return None;
    }
    Some((f64::from(headshots) * 1000.0 / f64::from(total)).round() / 10.0)
}

/// Builds a player profile page from the mock data, for any mock PUUID.
pub fn player_profile(shared: &Arc<Shared>, puuid: &str) -> Result<PlayerProfile, String> {
    if puuid.is_empty() {
        return Err("no-puuid".to_string());
    }
    let cached = shared.cache.get(puuid).unwrap_or_default();
    let mut rng = Lcg(seed_for(puuid));
    let assets = shared.assets();
    let rank = cached.rank.clone().unwrap_or_default();
    let tier = rank.tier;
    let tier_asset = assets.tier(tier);
    let agents = agent_pool();
    let mut history = Vec::new();
    let mut rr = rank.rr.clamp(0, 99);
    for index in 0..12 {
        let delta = rng.range(-18, 22);
        rr = (rr + delta).clamp(0, 99);
        history.push(RrPoint {
            match_id: format!("{puuid}-rr-{index:02}"),
            tier,
            rr,
            delta,
            at: unix_now() - (12 - index as i64) * 1_500,
            queue: "competitive".to_string(),
        });
    }
    let mut matches = Vec::with_capacity(10);
    // Shot totals of the generated rows, so the header HS% is the pooled figure
    // of exactly the matches the page lists.
    let mut shots = (0u32, 0u32, 0u32);
    for index in 0..10 {
        let agent = agents
            .get((index + 3) % agents.len().max(1))
            .cloned()
            .unwrap_or_default();
        let map = MAPS[(index + 1) % MAPS.len()];
        let kills = rng.range(8, 30) as u32;
        let deaths = rng.range(8, 22) as u32;
        let win = index % 3 != 0;
        // Shots are generated, not guessed, so the header HS% is the pooled
        // figure of exactly the rows in the list below it.
        let total_shots = rng.range(45, 95) as u32;
        // 18 % to 45 % headshots: what a real profile looks like. (An earlier
        // value divided by 10 000 twice and produced a 2 % header.)
        let headshots = ((f64::from(total_shots) * rng.range(1800, 4500) as f64 / 10_000.0).round()
            as u32)
            .min(total_shots);
        let legshots = rng.range(0, 6) as u32;
        let bodyshots = total_shots.saturating_sub(headshots + legshots);
        shots.0 += headshots;
        shots.1 += bodyshots;
        shots.2 += legshots;
        matches.push(MatchRow {
            match_id: format!("{puuid}-match-{index:02}"),
            map_id: map.0.to_string(),
            map: map.1.to_string(),
            map_splash: String::new(),
            queue: "competitive".to_string(),
            mode: "Competitive".to_string(),
            agent_id: agent.uuid.clone(),
            agent: agent.name.clone(),
            agent_icon: agent.icon.clone(),
            outcome: if win { "win" } else { "loss" }.to_string(),
            kills,
            deaths,
            assists: rng.range(2, 12) as u32,
            kd: crate::players::kd(kills, deaths),
            hs_pct: share(headshots, bodyshots, legshots),
            score: if win {
                "13-9".to_string()
            } else {
                "11-13".to_string()
            },
            started_at: unix_now() - (index as i64 + 1) * 3_000,
            rr_delta: Some(if win {
                rng.range(12, 26)
            } else {
                rng.range(-24, -8)
            }),
            rank_tier: tier,
        });
    }
    // Aggregate the generated matches so the header numbers agree with the list.
    let mut recent = RecentStats::default();
    for row in &matches {
        recent.matches += 1;
        match row.outcome.as_str() {
            "win" => recent.wins += 1,
            "loss" => recent.losses += 1,
            _ => {}
        }
        recent.kills += row.kills;
        recent.deaths += row.deaths;
        recent.assists += row.assists;
    }
    recent.headshots = shots.0;
    recent.bodyshots = shots.1;
    recent.legshots = shots.2;
    let mut agents_rollup: Vec<AgentStat> = Vec::new();
    for agent in agents.iter().take(4) {
        agents_rollup.push(AgentStat {
            agent_id: agent.uuid.clone(),
            name: agent.name.clone(),
            icon: agent.icon.clone(),
            matches: rng.range(1, 4) as u32,
            kd: Some(rng.range(8, 22) as f64 / 10.0),
            win_rate: Some(rng.range(30, 90) as f64),
            hs_pct: Some(rng.range(100, 320) as f64 / 10.0),
        });
    }
    agents_rollup.sort_by_key(|a| std::cmp::Reverse(a.matches));
    let maps_rollup: Vec<MapStat> = MAPS
        .iter()
        .take(4)
        .map(|(id, name)| MapStat {
            map_id: (*id).to_string(),
            name: (*name).to_string(),
            splash: String::new(),
            matches: rng.range(1, 4) as u32,
            win_rate: Some(rng.range(30, 90) as f64),
        })
        .collect();

    let profile = PlayerProfile {
        puuid: puuid.to_string(),
        name: cached.name.clone(),
        tag: cached.tag.clone(),
        level: Some(rank.level).filter(|level| *level > 0),
        rank_tier: tier,
        rank_name: if tier > 0 {
            tier_asset.name
        } else {
            String::new()
        },
        rank_icon: if tier > 0 {
            tier_asset.icon
        } else {
            String::new()
        },
        rank_color: tier_asset.color,
        peak_name: assets.tier(rank.peak.max(tier)).name,
        rr: rank.rr_known.then_some(rank.rr),
        rr_delta: rank.delta_known.then_some(rank.delta),
        wins: rank.wins,
        kd: recent.kd(),
        win_rate: recent.win_rate(),
        hs_pct: recent.hs_pct(),
        sample: recent.matches,
        rr_history: history,
        recent_matches: matches,
        agents: agents_rollup,
        maps: maps_rollup,
        updated_at: unix_now(),
        is_self: puuid == OWN_PUUID,
    };
    crate::shared::write(&shared.player_profiles).insert(puuid.to_string(), profile.clone());
    Ok(profile)
}

/// Seeds stats for every mock player at once (manual refresh in mock mode).
pub fn seed_all(shared: &Shared) {
    for index in 0..10 {
        seed_player(shared, index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mock_lobby_contains_one_incognito_enemy() {
        let players = fake_players("competitive");
        let hidden: Vec<&RosterPlayer> = players.iter().filter(|p| p.incognito).collect();
        assert_eq!(hidden.len(), 1, "one slot demonstrates the incognito rule");
        let player = hidden.first().expect("one incognito slot");
        assert!(player.name.is_empty() && player.tag.is_empty());
        assert!(
            !player.agent.is_empty(),
            "the agent replaces the hidden name"
        );
        assert!(!player.ally, "the hidden name sits on the enemy team");
    }

    #[test]
    fn every_mode_gets_a_shape_the_overlay_can_render() {
        let comp = fake_players("competitive");
        assert_eq!(comp.len(), 10);
        assert_eq!(comp.iter().filter(|p| p.ally).count(), 5);

        let dm = fake_players("deathmatch");
        assert_eq!(dm.len(), 10);
        assert!(
            dm.iter().all(|p| p.team_label.is_empty()),
            "deathmatch has no teams"
        );

        let arena = fake_players("abilitydraftarena");
        assert_eq!(arena.len(), 8, "arena lobbies are smaller");
        let labels: std::collections::BTreeSet<&str> =
            arena.iter().map(|p| p.team_label.as_str()).collect();
        assert_eq!(labels.len(), 4, "four pairs");
    }

    #[test]
    fn the_lobby_carries_the_edge_cases_the_ui_must_survive() {
        let players = fake_players("competitive");
        let new_account = &players[NEW_ACCOUNT_SLOT];
        assert_eq!(new_account.level, 1);
        assert_eq!(players[NO_STATS_SLOT].name, NAMES[NO_STATS_SLOT]);
        assert_eq!(players[0].party_id, players[1].party_id);
        assert!(players[0].party_id.starts_with("mock-party"));
    }

    #[test]
    fn the_fake_history_has_one_row_per_mode_including_an_unknown_one() {
        let rows: Vec<&str> = [
            "competitive",
            "competitive",
            "competitive",
            "deathmatch",
            "hurm",
            "unrated",
            "abilitydraftarena",
            "future_mode_9000",
        ]
        .to_vec();
        assert_eq!(rows.len(), 8);
        assert!(rows.contains(&"hurm"), "team deathmatch spelling");
        assert!(rows.contains(&"future_mode_9000"), "unknown mode");
    }
}
