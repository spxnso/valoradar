//! Mock driver for `--mock`.
//!
//! Produces the same snapshots and events as the real engine, from hardcoded
//! data, on a deterministic cycle: menu -> agent select (stats filling in) ->
//! live match -> menu. No lockfile, no Valorant, no network.

use std::sync::Arc;
use std::time::Duration;

use crate::roster::{RosterPlayer, Team};
use crate::shared::{write, MatchRow, Phase, Shared};
use crate::stats::{RankInfo, RecentStats, RrPoint};
use crate::util::unix_now;

/// Fake match id.
const MATCH_ID: &str = "mock-4d2f-11ee-b962-0242ac120002";
/// Fake own PUUID.
const OWN_PUUID: &str = "mock-self-0000-0000-0000-000000000000";
/// Fake own Riot ID.
const OWN_NAME: &str = "Valoradar";
/// Fake own tag.
const OWN_TAG: &str = "MOCK";

const NAMES: [&str; 10] = [
    "Nova", "Vex", "Echo", "Kite", "Rune", "Sable", "Talon", "Wisp", "Zephyr", "Onyx",
];
const TAGS: [&str; 4] = ["EUW", "NA1", "EUNE", "TR1"];
/// Enemy slot whose Riot ID Riot hides in mock mode: the overlay has to fall
/// back to the agent name there.
const INCOGNITO_SLOT: usize = 7;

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

/// Runs the mock cycle forever.
pub async fn run(shared: Arc<Shared>) {
    shared.publish(|snapshot| {
        snapshot.self_puuid = OWN_PUUID.to_string();
        snapshot.self_name = format!("{OWN_NAME}#{OWN_TAG}");
        snapshot.mode = "mock".to_string();
    });
    publish_profile(&shared);

    loop {
        // Menu: overlay hidden, no busy work.
        write(&shared.raw_roster).clear();
        shared.publish(|snapshot| {
            snapshot.phase = Phase::Menu;
            snapshot.match_id.clear();
            snapshot.roster.clear();
            snapshot.fetching = 0;
            snapshot.note = "mock · in menu".to_string();
        });
        shared.apply_overlay();
        tokio::time::sleep(Duration::from_secs(6)).await;

        // Agent select: ten players appear, stats arrive in pairs.
        enter_match(&shared, Phase::AgentSelect).await;
        for wave in 0..5 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            seed_wave(&shared, wave * 2);
            shared.rebuild_roster();
        }
        tokio::time::sleep(Duration::from_secs(12)).await;

        // Live match: everything cached, state polling only.
        enter_match(&shared, Phase::InMatch).await;
        tokio::time::sleep(Duration::from_secs(35)).await;
    }
}

async fn enter_match(shared: &Arc<Shared>, phase: Phase) {
    let players = fake_players();
    write(&shared.raw_roster).clone_from(&players);
    shared.publish(|snapshot| {
        snapshot.phase = phase;
        snapshot.match_id = MATCH_ID.to_string();
        snapshot.note = format!("mock · {}", phase.label());
        snapshot.fetching = u32::try_from(players.len() * 2).unwrap_or(0);
        snapshot.roster.clear();
    });
    shared.rebuild_roster();
    shared.apply_overlay();
}

fn fake_players() -> Vec<RosterPlayer> {
    (0..10)
        .map(|index| RosterPlayer {
            puuid: player_puuid(index),
            name: if index == INCOGNITO_SLOT {
                String::new()
            } else {
                NAMES[index].to_string()
            },
            tag: if index == INCOGNITO_SLOT {
                String::new()
            } else {
                TAGS[index % TAGS.len()].to_string()
            },
            team: if index < 5 { Team::Blue } else { Team::Red },
            ally: index < 5,
            agent: agent_uuids()
                .get(index % agent_uuids().len().max(1))
                .cloned()
                .unwrap_or_default(),
            incognito: index == INCOGNITO_SLOT,
            level: 20,
        })
        .collect()
}

/// Puuid for a mock lobby slot; slot 0 is the local player, so the overlay's
/// own-row highlight is visible in mock mode too.
fn player_puuid(index: usize) -> String {
    if index == 0 {
        OWN_PUUID.to_string()
    } else {
        format!("mock-player-{index:02}")
    }
}

fn agent_uuids() -> Vec<String> {
    // Fallback agent table: always present, so mock mode needs no network.
    crate::assets::fallback_agents()
        .keys()
        .cloned()
        .collect::<Vec<_>>()
}

/// Seeds deterministic stats for two players of the lobby.
fn seed_wave(shared: &Shared, start: usize) {
    for index in start..(start + 2).min(10) {
        let puuid = player_puuid(index);
        let mut rng = Lcg(0x9E37_79B9_7F4A_7C15 ^ (index as u64 + 1));
        let tier = rng.range(3, 25);
        let rank = RankInfo {
            tier,
            rr: rng.range(0, 99),
            delta: rng.range(-22, 24),
            peak: (tier + rng.range(0, 3)).min(25),
            wins: rng.range(4, 120),
            level: rng.range(18, 480),
        };
        let recent = RecentStats {
            matches: 5,
            wins: rng.range(0, 5) as u32,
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
}

/// Publishes the fake own profile.
pub fn publish_profile(shared: &Arc<Shared>) {
    let assets = shared.assets();
    let mut rng = Lcg(0x1234_5678_9ABC_DEF0);
    let tier = 20;
    let mut rr = 42;
    let mut history: Vec<RrPoint> = Vec::with_capacity(20);
    for index in 0..20 {
        let delta = rng.range(-19, 24);
        rr = (rr + delta).clamp(0, 99);
        history.push(RrPoint {
            match_id: format!("mock-history-{index:02}"),
            tier,
            rr,
            delta,
            at: unix_now() - (20 - index as i64) * 1_800,
        });
    }
    let mut matches = Vec::with_capacity(10);
    for index in 0..10 {
        // A small pool so the per-agent breakdown has repeats to group: four
        // agents over ten games reads like a real history.
        let pool = [2usize, 5, 8, 2, 11, 5, 2, 8, 11, 5];
        let agent = assets
            .agents
            .values()
            .nth(pool[index % pool.len()] % assets.agents.len().max(1))
            .cloned()
            .unwrap_or_default();
        let kills = rng.range(8, 30) as u32;
        let deaths = rng.range(8, 22) as u32;
        let won = index % 3 != 0;
        // A win always gains RR and a loss always costs it, as in the real game.
        let rr_delta = if won {
            rng.range(14, 26)
        } else {
            rng.range(-24, -12)
        };
        matches.push(MatchRow {
            match_id: format!("mock-match-{index:02}"),
            map: ["Ascent", "Bind", "Haven", "Lotus", "Split", "Sunset"][index % 6].to_string(),
            queue: "competitive".to_string(),
            agent: agent.name,
            agent_icon: agent.icon,
            won,
            kills,
            deaths,
            assists: rng.range(2, 12) as u32,
            kd: if deaths == 0 {
                kills as f64
            } else {
                (kills as f64 / deaths as f64 * 10.0).round() / 10.0
            },
            hs_pct: rng.range(80, 320) as f64 / 10.0,
            score: if index % 3 == 0 { "9-13" } else { "13-8" }.to_string(),
            started_at: unix_now() - (index as i64 + 1) * 2_400,
            rr_delta,
            rank_tier: tier,
        });
    }
    let tier_asset = assets.tier(tier);
    let peak = assets.tier(22);
    let recent = RecentStats {
        matches: 5,
        wins: 3,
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
        profile.level = 214;
        profile.rank_tier = tier;
        profile.rank_name = tier_asset.name;
        profile.rank_icon = tier_asset.icon;
        profile.rank_color = tier_asset.color;
        profile.rr = rr;
        profile.rr_delta = history.last().map_or(0, |point| point.delta);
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

/// Seeds stats for every mock player at once (manual refresh in mock mode).
pub fn seed_all(shared: &Shared) {
    for wave in 0..5 {
        seed_wave(shared, wave * 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mock_lobby_contains_one_incognito_enemy() {
        let players = fake_players();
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
}
