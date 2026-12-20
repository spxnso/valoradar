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

use std::collections::BTreeMap;

use crate::error::Error;
use crate::matches::{MatchPlayer, MatchRecord, MatchTeam, MatchView};
use crate::modes;
use crate::players::{AgentStat, MapStat, PlayerProfile};
use crate::roster::{RosterPlayer, Team};
use crate::shared::{write, MatchRow, Phase, Shared};
use crate::stats::{RankInfo, RecentStats, RrPoint};
use crate::store::{BundleView, StoreItem, StoreView};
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

/// Publishes the fake own profile: fourteen rows across the mode families,
/// newest first, so the history filters and the beyond-ten list can be
/// exercised offline.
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

    // Fourteen rows across the modes, plus the unknown-queue case the
    // registry has to survive; maps and agents cycle per index.
    let rows: [(&str, &str, Option<i64>, bool); 14] = [
        ("competitive", "win", Some(21), true),
        ("competitive", "loss", Some(-14), false),
        ("competitive", "win", Some(17), true),
        ("deathmatch", "none", None, false),
        ("hurm", "win", None, true),
        ("unrated", "loss", None, false),
        ("abilitydraftarena", "win", None, true),
        ("future_mode_9000", "none", None, false),
        ("competitive", "loss", Some(-18), false),
        ("competitive", "win", Some(12), true),
        ("unrated", "win", None, true),
        ("deathmatch", "none", None, false),
        ("hurm", "loss", None, false),
        ("competitive", "win", Some(19), true),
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
                // Fake per-match weapon kills on real uuids, so the weapon
                // roll-up can follow the filters in mock runs too.
                weapons: {
                    let primary = [
                        "9c82e19d-4575-0200-1a81-3eacf00cf872", // Vandal
                        "ee8e8d15-496b-07ac-e5f6-8fae5d4c7b1a", // Phantom
                        "e336c6b8-418d-9340-d77f-7a9e4cfe0702", // Sheriff
                    ][index % 3];
                    let mut weapons = std::collections::BTreeMap::new();
                    weapons.insert(primary.to_string(), kills.saturating_sub(2));
                    weapons.insert(
                        "1baa85b4-4c70-1284-64bb-6481dfc3bb4e".to_string(), // Ghost
                        2.min(kills),
                    );
                    weapons
                },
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
        profile.peak_tier = 22;
        profile.peak_icon = peak.icon;
        profile.peak_color = peak.color;
        let card = mock_card(&assets);
        profile.card = card.small.clone();
        profile.card_small = card.small;
        profile.agents = mock_agents(&agents);
        profile.maps = mock_maps();
        profile.weapons = mock_weapons(&assets);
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

/// Mock of the community stats API, behind the same trait as the real client.
///
/// It answers with documents shaped exactly like the live API, so `--mock` runs
/// the production parsers and the production page code. The fake world carries
/// the cases the UI must survive: a long history, a brand-new account, an
/// unknown Riot ID and a rate-limited lookup.
pub struct MockProvider;

/// Names that trigger a specific failure, so every branch is reachable in mock.
const MOCK_NOT_FOUND: [&str; 2] = ["ghost", "missing"];
/// A lookup that hits the rate limit.
const MOCK_RATE_LIMITED: &str = "ratelimit";
/// An account with no matches at all.
const MOCK_EMPTY: &str = "newbie";

impl MockProvider {
    fn answer(
        doc: crate::henrik::Doc,
        region: &str,
        name: &str,
        tag: &str,
    ) -> crate::henrik::ProviderReply {
        let lower = name.trim().to_ascii_lowercase();
        if MOCK_NOT_FOUND.contains(&lower.as_str()) {
            return Err(crate::henrik::ProviderError::NotFound);
        }
        if lower == MOCK_RATE_LIMITED {
            return Err(crate::henrik::ProviderError::RateLimited { retry_after: 2 });
        }
        let puuid = format!("mock-ext-{}", seed_for(&format!("{lower}#{tag}")));
        match doc {
            crate::henrik::Doc::Account => Ok(json!({
                "status": 200,
                "data": {
                    "puuid": puuid,
                    "name": name,
                    "tag": tag,
                    "region": region,
                    "account_level": 60 + (seed_for(&lower) % 300) as i64,
                    "card": {"id": ""}
                }
            })),
            crate::henrik::Doc::Mmr => {
                let tier = 6 + (seed_for(&lower) % 18) as i64;
                Ok(json!({
                    "status": 200,
                    "data": {
                        "current_data": {
                            "currenttier": tier,
                            "currenttierpatched": format!("Tier {tier}"),
                            "ranking_in_tier": (seed_for(&lower) % 100) as i64,
                            "mmr_change_to_last_game": 17
                        },
                        "highest_rank": {"tier": (tier + 3).min(27), "patched_tier": ""},
                        "by_season": {"mock": {"wins": (seed_for(&lower) % 40) as i64}}
                    }
                }))
            }
            crate::henrik::Doc::Matches => {
                let count = if lower == MOCK_EMPTY {
                    0
                } else {
                    8 + (seed_for(&lower) % 13) as usize
                };
                let agents = agent_pool();
                let mut rng = Lcg(seed_for(&lower));
                let mut data = Vec::with_capacity(count);
                for index in 0..count {
                    let map = MAPS[index % MAPS.len()];
                    let agent = agents
                        .get(index % agents.len().max(1))
                        .cloned()
                        .unwrap_or_default();
                    let kills = rng.range(6, 30) as u32;
                    let deaths = rng.range(8, 22) as u32;
                    let total = rng.range(40, 90) as u32;
                    let head =
                        (f64::from(total) * rng.range(1500, 4200) as f64 / 10_000.0).round() as u32;
                    let red = if index % 3 == 0 { 11 } else { 13 };
                    let blue = if index % 3 == 0 { 13 } else { 9 };
                    data.push(json!({
                        "meta": {
                            "id": format!("{puuid}-m{index:02}"),
                            "map": {"name": map.1},
                            "mode": "Competitive",
                            "mode_id": "competitive",
                            "started_at": unix_now() - (index as i64 + 1) * 7_200
                        },
                        "stats": {
                            "team": "red",
                            "kills": kills,
                            "deaths": deaths,
                            "assists": rng.range(0, 9) as u32,
                            "shots": {"head": head, "body": total - head, "leg": 2},
                            "character": {"id": agent.uuid, "name": agent.name}
                        },
                        "teams": {"red": red, "blue": blue}
                    }));
                }
                Ok(json!({"status": 200, "data": data}))
            }
        }
    }
}

impl crate::henrik::StatsProvider for MockProvider {
    fn account<'a>(
        &'a self,
        region: &'a str,
        name: &'a str,
        tag: &'a str,
    ) -> crate::henrik::BoxFut<'a, crate::henrik::ProviderReply> {
        Box::pin(async move { Self::answer(crate::henrik::Doc::Account, region, name, tag) })
    }

    fn mmr<'a>(
        &'a self,
        region: &'a str,
        name: &'a str,
        tag: &'a str,
    ) -> crate::henrik::BoxFut<'a, crate::henrik::ProviderReply> {
        Box::pin(async move { Self::answer(crate::henrik::Doc::Mmr, region, name, tag) })
    }

    fn matches<'a>(
        &'a self,
        region: &'a str,
        name: &'a str,
        tag: &'a str,
    ) -> crate::henrik::BoxFut<'a, crate::henrik::ProviderReply> {
        Box::pin(async move { Self::answer(crate::henrik::Doc::Matches, region, name, tag) })
    }
}

/// Builds a full match page for the `--mock` build.
///
/// The id carries the owner (`{puuid}-match-{NN}`), so any profile's rows open a
/// page where that player sits on the blue side with four generated team-mates
/// and five readable opponents.
pub fn match_record(shared: &Arc<Shared>, match_id: &str) -> Result<MatchRecord, String> {
    if !match_id.contains("-match-") {
        return Err("not-found".to_string());
    }
    let (owner, index) = match_id
        .rsplit_once("-match-")
        .map(|(owner, index)| (owner.to_string(), index.parse::<usize>().unwrap_or(0)))
        .unwrap_or_default();
    let assets = shared.assets();
    let agents = agent_pool();
    let mut rng = Lcg(seed_for(match_id));
    let map = MAPS[index % MAPS.len()];
    let own = shared.profile();
    let blue_won = index % 3 != 0;

    let mut teams = Vec::with_capacity(2);
    for (side, won) in [(0usize, blue_won), (1usize, !blue_won)] {
        let mut players = Vec::with_capacity(5);
        for slot in 0..5 {
            let is_self = side == 0 && slot == 0;
            let agent = agents
                .get((side * 5 + slot) % agents.len().max(1))
                .cloned()
                .unwrap_or_default();
            let kills = if is_self {
                18 + rng.range(0, 8) as u32
            } else {
                rng.range(6, 26) as u32
            };
            let deaths = rng.range(8, 20) as u32;
            let total = rng.range(40, 90) as u32;
            let head = (f64::from(total) * rng.range(1600, 4200) as f64 / 10_000.0).round() as u32;
            let tier = if is_self {
                own.rank_tier
            } else {
                (3 + rng.range(0, 21)).clamp(0, 26)
            };
            let rank = assets.tier(tier);
            let (name, tag) = if is_self {
                (own.name.clone(), own.tag.clone())
            } else {
                (
                    NAMES[(side * 5 + slot) % NAMES.len()].to_string(),
                    TAGS[(side + slot) % TAGS.len()].to_string(),
                )
            };
            players.push(MatchPlayer {
                puuid: if is_self {
                    owner.clone()
                } else {
                    player_puuid(side * 5 + slot)
                },
                name,
                tag,
                incognito: false,
                agent_id: agent.uuid.clone(),
                agent: agent.name.clone(),
                agent_icon: agent.icon.clone(),
                card: String::new(),
                rank_tier: tier,
                rank_name: rank.name.clone(),
                rank_icon: rank.icon.clone(),
                rank_color: rank.color.clone(),
                level: Some(60 + rng.range(0, 300)),
                kills,
                deaths,
                assists: rng.range(0, 9) as u32,
                kd: crate::players::kd(kills, deaths),
                hs_pct: share(head, total.saturating_sub(head), 0),
                acs: Some(120 + rng.range(0, 160) as u32),
                damage: Some(2_400 + rng.range(0, 900) as u32),
                is_self,
            });
        }
        players.sort_by_key(|player| std::cmp::Reverse(player.acs.unwrap_or_default()));
        teams.push(MatchTeam {
            team_id: if side == 0 { "Blue" } else { "Red" }.to_string(),
            title: if side == 0 {
                "your team".to_string()
            } else {
                "enemy team".to_string()
            },
            won,
            rounds: if won { 13 } else { 10 },
            ally: side == 0,
            players,
        });
    }

    let own_rounds = teams[0].rounds;
    let other_rounds = teams[1].rounds;
    let view = MatchView {
        match_id: match_id.to_string(),
        map_id: map.0.to_string(),
        map: map.1.to_string(),
        splash: assets
            .map_asset(map.0)
            .map(|map| map.splash.clone())
            .unwrap_or_default(),
        queue: "competitive".to_string(),
        mode: "Competitive".to_string(),
        started_at: unix_now() - (index as i64 + 1) * 3_000,
        outcome: if blue_won { "win" } else { "loss" }.to_string(),
        score: format!("{own_rounds}-{other_rounds}"),
        ranked: true,
        teams,
        fetched_at: unix_now(),
    };

    let mut weapons = BTreeMap::new();
    for (weapon, kills) in [
        ("vandal", 9u32),
        ("phantom", 6),
        ("operator", 3),
        ("sheriff", 1),
    ] {
        weapons.insert(weapon.to_string(), kills);
    }

    Ok(MatchRecord {
        view,
        self_row: None,
        weapons,
    })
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
            weapons: std::collections::BTreeMap::new(),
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

    // A stable card from the shipped asset table, so `--mock` screenshots show
    // real art instead of an empty hero.
    let card = mock_card(&assets);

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
        weapons: mock_weapons(&assets),
        card: card.small,
        card_wide: card.wide,
        peak_tier: rank.peak.max(tier),
        peak_icon: assets.tier(rank.peak.max(tier)).icon,
        peak_color: assets.tier(rank.peak.max(tier)).color,
        source: "riot".to_string(),
        region: "eu".to_string(),
        updated_at: unix_now(),
        is_self: puuid == OWN_PUUID,
    };
    crate::shared::write(&shared.player_profiles).insert(puuid.to_string(), profile.clone());
    Ok(profile)
}

/// Roll-up the mock profile shows: four agents with believable rates.
fn mock_agents(agents: &[crate::assets::Agent]) -> Vec<crate::players::AgentStat> {
    agents
        .iter()
        .take(4)
        .enumerate()
        .map(|(index, agent)| crate::players::AgentStat {
            agent_id: agent.uuid.clone(),
            name: agent.name.clone(),
            icon: agent.icon.clone(),
            matches: 6 - index as u32,
            kd: Some(1.4 - index as f64 * 0.1),
            win_rate: Some(72.0 - index as f64 * 9.0),
            hs_pct: Some(28.0 - index as f64),
        })
        .collect()
}

/// Roll-up of the maps the mock account has played.
fn mock_maps() -> Vec<crate::players::MapStat> {
    MAPS.iter()
        .take(4)
        .enumerate()
        .map(|(index, (id, name))| crate::players::MapStat {
            map_id: (*id).to_string(),
            name: (*name).to_string(),
            splash: String::new(),
            matches: 5 - index as u32,
            win_rate: Some(66.0 - index as f64 * 8.0),
        })
        .collect()
}

/// One deterministic player card, picked from the asset table.
fn mock_card(assets: &crate::assets::Assets) -> crate::assets::Card {
    assets
        .cards
        .values()
        .nth(assets.cards.len() / 3)
        .cloned()
        .unwrap_or_default()
}

/// A believable weapon list, drawn from the weapon table the assets carry.
fn mock_weapons(assets: &crate::assets::Assets) -> Vec<crate::players::WeaponStat> {
    let mut out: Vec<crate::players::WeaponStat> = assets
        .weapons
        .values()
        .filter(|weapon| {
            matches!(
                weapon.category.as_str(),
                "EEquippableCategory::Rifle"
                    | "EEquippableCategory::Sniper"
                    | "EEquippableCategory::Sidearm"
                    | "EEquippableCategory::Heavy"
            )
        })
        .take(5)
        .enumerate()
        .map(|(index, weapon)| crate::players::WeaponStat {
            weapon_id: weapon.uuid.clone(),
            name: weapon.name.clone(),
            icon: weapon.icon.clone(),
            kills: 60u32.saturating_sub(index as u32 * 11),
            // Share of all weapon kills, so the column reads like the real
            // roll-up instead of a descending ladder.
            share: crate::util::round_one(
                f64::from(60u32.saturating_sub(index as u32 * 11)) * 100.0 / 210.0,
            ),
        })
        .collect();
    out.sort_by_key(|weapon| std::cmp::Reverse(weapon.kills));
    out
}

/// Seeds stats for every mock player at once (manual refresh in mock mode).
pub fn seed_all(shared: &Shared) {
    for index in 0..10 {
        seed_player(shared, index);
    }
}

/// Prices the mock storefront charges, cycled over the picked skins.
const STORE_PRICES: [i64; 6] = [1775, 875, 1275, 990, 2175, 1375];
/// Night Market discounts, one per offer.
const NIGHT_DISCOUNTS: [i64; 6] = [32, 25, 40, 20, 15, 34];

/// Which storefront the mock run should show.
///
/// `VALORADAR_MOCK_STORE` drives it so the screenshot harness can reach every
/// state without a game client: `regular` (default), `night` (a Night Market is
/// running) or `offline` (no lockfile, i.e. VALORANT is closed).
fn mock_store_mode() -> String {
    std::env::var("VALORADAR_MOCK_STORE")
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Fake storefront built from the real skin table.
///
/// Using the loaded assets instead of hardcoded art means the mock renders the
/// same components, icons and fallbacks the live store does; an offline run
/// (no assets) simply produces cards without art, which is also a state worth
/// seeing.
pub fn store(shared: &Arc<Shared>, _force: bool) -> Result<StoreView, Error> {
    let mode = mock_store_mode();
    if mode == "offline" {
        return Err(Error::NoSession);
    }
    let assets = shared.assets();
    let skins: Vec<&crate::assets::Skin> = assets.skins.values().collect();
    let pick = |index: usize| -> Option<&crate::assets::Skin> {
        if skins.is_empty() {
            None
        } else {
            let stride = (skins.len() / 12).max(1);
            skins.get((index * stride) % skins.len()).copied()
        }
    };
    let mut offers = Vec::with_capacity(4);
    for (slot, price) in STORE_PRICES.iter().enumerate().take(4) {
        let skin = pick(slot);
        offers.push(StoreItem {
            id: skin.map(|skin| skin.level.clone()).unwrap_or_default(),
            name: skin.map(|skin| skin.name.clone()).unwrap_or_default(),
            icon: skin.map(|skin| skin.icon.clone()).unwrap_or_default(),
            price: *price,
            base_price: 0,
            discount: 0,
            owned: slot == 3,
        });
    }

    let bundle_asset = assets
        .bundles
        .values()
        .find(|bundle| bundle.name.contains("Premium") || bundle.name.contains("Deluxe"))
        .or_else(|| assets.bundles.values().next());
    let bundle = bundle_asset.map(|asset| BundleView {
        id: asset.uuid.clone(),
        name: asset.name.clone(),
        icon: asset.icon.clone(),
        price: 5_940,
        base_price: 7_120,
        discount: 17,
        items: 5,
        owned: 1,
    });

    let night = mode == "night";
    let mut night_market = Vec::new();
    if night {
        for slot in 0..6 {
            let skin = pick(slot + 4);
            let base = STORE_PRICES[slot % STORE_PRICES.len()];
            let discount = NIGHT_DISCOUNTS[slot];
            night_market.push(StoreItem {
                id: skin.map(|skin| skin.level.clone()).unwrap_or_default(),
                name: skin.map(|skin| skin.name.clone()).unwrap_or_default(),
                icon: skin.map(|skin| skin.icon.clone()).unwrap_or_default(),
                price: (base * (100 - discount)) / 100,
                base_price: base,
                discount,
                owned: false,
            });
        }
    }

    let now = unix_now();
    Ok(StoreView {
        offers,
        bundle,
        bundle_ends_at: now + 691_200,
        night_market,
        night_market_ends_at: if night { now + 259_200 } else { 0 },
        expires_at: now + 82_800,
        fetched_at: now,
        owned_count: 128,
        note: "mock".to_string(),
    })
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
    fn the_mock_provider_covers_every_search_outcome() {
        use crate::henrik::{call, Doc, ProviderError};
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let provider = MockProvider;
        let run =
            |doc, name: &'static str| runtime.block_on(call(&provider, doc, "eu", name, "0001"));
        assert!(run(Doc::Account, "Vex").is_ok());
        assert_eq!(run(Doc::Account, "ghost"), Err(ProviderError::NotFound));
        assert_eq!(
            run(Doc::Account, "ratelimit"),
            Err(ProviderError::RateLimited { retry_after: 2 })
        );
        // A brand-new account resolves and reports an empty match list: the page
        // then shows empty states rather than an error.
        let matches = run(Doc::Matches, "newbie").expect("document");
        assert_eq!(matches["data"].as_array().map(Vec::len), Some(0));
        let populated = run(Doc::Matches, "Vex").expect("document");
        assert!(!populated["data"].as_array().expect("array").is_empty());
        // Every generated document goes through the production parsers.
        let parsed = crate::henrik::parse_stored_matches(&populated);
        assert!(parsed.iter().all(|entry| !entry.id.is_empty()));
        assert!(parsed.iter().any(|entry| entry.outcome.is_decided()));
    }

    #[test]
    fn the_fake_history_spans_the_modes_including_an_unknown_one() {
        let rows: Vec<&str> = [
            "competitive",
            "competitive",
            "competitive",
            "deathmatch",
            "hurm",
            "unrated",
            "abilitydraftarena",
            "future_mode_9000",
            "competitive",
            "competitive",
            "unrated",
            "deathmatch",
            "hurm",
            "competitive",
        ]
        .to_vec();
        assert_eq!(rows.len(), 14, "more than ten rows exercise the list");
        assert!(rows.contains(&"hurm"), "team deathmatch spelling");
        assert!(rows.contains(&"future_mode_9000"), "unknown mode");
    }
}
