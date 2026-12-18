//! The adaptive game-state engine.
//!
//! One task owns the polling loop. Per cycle it performs at most two tiny
//! requests and only changes behaviour when the state changes:
//!
//! | phase        | requests per cycle            | interval |
//! |--------------|-------------------------------|----------|
//! | offline      | none (lockfile file read only) | 10 s     |
//! | menu         | 1-2 (pregame probe, then core-game probe) | 10 s |
//! | agent select | 1 (pregame probe)             | 3 s      |
//! | in match     | 1 (core-game probe)           | 10 s     |
//!
//! Roster and stats are fetched **once** per match: a generation counter is
//! bumped on every match change, and [`Shared::claim`] guarantees each PUUID is
//! attempted at most once per generation. Stats jobs from older generations
//! observe the mismatch and stop at their next checkpoint.
//!
//! The credential source is pluggable: the local lockfile on desktop, Riot
//! Sign-On ([`crate::rso`]) on Android. Everything below the credential step
//! is identical, and the RSO path polls only while the app is in the
//! foreground.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::task::JoinHandle;

use crate::auth;
use crate::endpoints;
use crate::error::{Error, Result};
use crate::http::{LocalAuth, RiotAuth};
use crate::lockfile::{self, Lockfile};
use crate::roster;
use crate::shared::{read, write, Phase, Shared};
use crate::stats::{self, RecentStats};
use crate::util::{json_str, unix_now};

/// Players resolved in parallel while filling the lobby.
const STATS_CONCURRENCY: usize = 4;
/// Live matches need a few polls before all ten players are loaded.
const MAX_ROSTER_ATTEMPTS: u8 = 6;
/// Recent matches used for K/D and win rate.
const RECENT_LEN: usize = 5;

/// Runs the engine until the process exits.
pub async fn run(shared: Arc<Shared>) {
    let mut engine = Engine::new(shared);
    // The client version lives in the static assets, and Riot answers `404` to
    // remote reads made with the fallback version. Wait for the asset fetch (a
    // fresh install or a schema bump has nothing cached) before the first poll:
    // otherwise the very first profile refresh fails and the dashboard shows an
    // error until the next scheduled retry.
    for _ in 0..50 {
        if !engine.shared.client_version().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    loop {
        let delay = engine.tick().await;
        tokio::time::sleep(delay).await;
    }
}

struct Engine {
    shared: Arc<Shared>,
    local_auth: Option<LocalAuth>,
    lockfile: Option<Lockfile>,
    remote_auth: Option<RiotAuth>,
    remote_auth_key: String,
    ctx: Option<MatchCtx>,
    stats_job: Option<JoinHandle<()>>,
    profile_job: Option<JoinHandle<()>>,
    profile_bootstrapped: bool,
    /// Mode learned from an explicit `queueID` (agent select) together with the
    /// match it belongs to. Core-game payloads carry only a `ModeID` blueprint,
    /// where `Bomb` is both competitive and unrated, so the queue from agent
    /// select is authoritative for the rest of that match.
    match_mode: Option<(String, crate::modes::ModeInfo)>,
}

struct MatchCtx {
    phase: Phase,
    match_id: String,
    roster_attempts: u8,
}

#[derive(Debug)]
struct Probe {
    phase: Phase,
    match_id: String,
}

impl Engine {
    fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            local_auth: None,
            lockfile: None,
            remote_auth: None,
            remote_auth_key: String::new(),
            ctx: None,
            stats_job: None,
            profile_job: None,
            profile_bootstrapped: false,
            match_mode: None,
        }
    }

    /// One poll cycle; returns how long to wait before the next one.
    async fn tick(&mut self) -> Duration {
        let now = unix_now();

        // The RSO path polls only while the app is in the foreground:
        // Android kills background work anyway and every request costs battery.
        if self.shared.auth_source == auth::AuthSource::Rso && !self.shared.is_active() {
            return self.interval();
        }

        // 1-2. Credentials, from the lockfile or from Riot Sign-On.
        let ready = match self.shared.auth_source {
            auth::AuthSource::Lockfile => self.acquire_lockfile(now).await,
            auth::AuthSource::Rso => self.acquire_rso(now).await,
        };
        if !ready {
            return self.interval();
        }
        if !self.profile_bootstrapped {
            self.profile_bootstrapped = true;
            self.spawn_profile_refresh();
        }

        // 3. Single state probe.
        let probe = match self.probe().await {
            Ok(probe) => probe,
            Err(err) => {
                self.handle_error(&err);
                self.shared
                    .set_note(format!("state probe failed ({})", err.kind()));
                return self.interval();
            }
        };

        match probe.phase {
            Phase::Offline | Phase::Menu => self.enter_menu(),
            phase => self.enter_match(phase, &probe.match_id).await,
        }
        self.shared.apply_overlay();
        self.interval()
    }

    /// Lockfile credential path (desktop): one file read plus two local
    /// requests when the session is stale. Returns false when this cycle must
    /// stop (client absent, credentials unavailable).
    async fn acquire_lockfile(&mut self, now: i64) -> bool {
        // 1. Lockfile: one small file read, never network.
        let lockfile = match lockfile::read().await {
            Ok(lockfile) => lockfile,
            Err(err) => {
                self.go_offline(&err);
                return false;
            }
        };
        if self
            .lockfile
            .as_ref()
            .is_some_and(|previous| !previous.same_client(&lockfile))
        {
            // The client restarted: every token and session belongs to the old port.
            self.reset_credentials();
        }
        if self.local_auth.is_none() {
            match LocalAuth::new(&lockfile.password) {
                Ok(local) => self.local_auth = Some(local),
                Err(err) => {
                    self.shared
                        .set_note(format!("lockfile rejected ({})", err.kind()));
                    return false;
                }
            }
        }
        self.lockfile = Some(lockfile.clone());

        // 2. Credentials: two local requests, only when missing or stale.
        if let Err(err) = self.ensure_auth(&lockfile, now).await {
            self.handle_error(&err);
            self.shared
                .set_note(format!("credentials unavailable ({})", err.kind()));
            return false;
        }
        true
    }

    /// RSO credential path (Android): refreshes the OAuth tokens when stale and
    /// mirrors them into the shared credential store, so every consumer works
    /// unchanged. Returns false when this cycle must stop.
    async fn acquire_rso(&mut self, now: i64) -> bool {
        match crate::rso::ensure_fresh(&self.shared, now).await {
            Ok(true) => {}
            Ok(false) => {
                self.go_offline_note(crate::rso::signed_out_note(&self.shared));
                return false;
            }
            Err(err) => {
                self.handle_error(&err);
                self.shared
                    .set_note(format!("sign-in refresh failed ({})", err.kind()));
                return false;
            }
        }
        if let Some((key, session, tokens)) = crate::rso::credentials(&self.shared) {
            if !read(&self.shared.auth).is_ready(&key, now) {
                let name = session.riot_id();
                let puuid = session.puuid.clone();
                write(&self.shared.auth).apply(&key, session, tokens);
                self.shared.publish(|snapshot| {
                    snapshot.self_puuid = puuid;
                    snapshot.self_name = name;
                });
            }
        }
        if let Err(err) = self.refresh_remote_auth() {
            self.handle_error(&err);
            self.shared
                .set_note(format!("credentials unavailable ({})", err.kind()));
            return false;
        }
        true
    }

    fn interval(&self) -> Duration {
        Duration::from_millis(self.shared.poll_interval_ms())
    }

    /// Two-request probe: agent select first, then live match.
    ///
    /// In a live match the core-game probe runs first so an ongoing match costs a
    /// single request per cycle.
    async fn probe(&mut self) -> Result<Probe> {
        let puuid = read(&self.shared.snapshot).self_puuid.clone();
        if puuid.is_empty() {
            return Err(Error::NoSession);
        }
        let in_match = self
            .ctx
            .as_ref()
            .is_some_and(|ctx| ctx.phase == Phase::InMatch);

        if in_match {
            if let Some(match_id) = self.player_match(Phase::InMatch, &puuid).await? {
                return Ok(Probe {
                    phase: Phase::InMatch,
                    match_id,
                });
            }
            if let Some(match_id) = self.player_match(Phase::AgentSelect, &puuid).await? {
                return Ok(Probe {
                    phase: Phase::AgentSelect,
                    match_id,
                });
            }
        } else {
            if let Some(match_id) = self.player_match(Phase::AgentSelect, &puuid).await? {
                return Ok(Probe {
                    phase: Phase::AgentSelect,
                    match_id,
                });
            }
            if let Some(match_id) = self.player_match(Phase::InMatch, &puuid).await? {
                return Ok(Probe {
                    phase: Phase::InMatch,
                    match_id,
                });
            }
        }
        Ok(Probe {
            phase: Phase::Menu,
            match_id: String::new(),
        })
    }

    async fn player_match(&self, phase: Phase, puuid: &str) -> Result<Option<String>> {
        let auth = self.riot_auth()?;
        let region = self.shared.region();
        let path = match phase {
            Phase::InMatch => endpoints::path::coregame_player(puuid),
            _ => endpoints::path::pregame_player(puuid),
        };
        match self
            .shared
            .http
            .glz_get::<Value>(&region, &path, auth)
            .await
        {
            Ok(value) => Ok(parse_match_ref(&value)),
            Err(err) if err.is_not_found() => Ok(None),
            Err(err) => Err(err),
        }
    }

    async fn enter_match(&mut self, phase: Phase, match_id: &str) {
        let unchanged = self
            .ctx
            .as_ref()
            .is_some_and(|ctx| ctx.phase == phase && ctx.match_id == match_id);
        if unchanged {
            // A new live match may still be loading players.
            let loaded = read(&self.shared.raw_roster).len();
            let attempts = self.ctx.as_ref().map_or(0, |ctx| ctx.roster_attempts);
            if phase == Phase::InMatch && loaded < 10 && attempts < MAX_ROSTER_ATTEMPTS {
                let generation = self.shared.generation();
                self.load_roster(generation).await;
            }
            return;
        }

        let generation = self.shared.next_generation();
        self.ctx = Some(MatchCtx {
            phase,
            match_id: match_id.to_string(),
            roster_attempts: 0,
        });
        write(&self.shared.raw_roster).clear();
        self.shared.publish(|snapshot| {
            snapshot.phase = phase;
            snapshot.match_id = match_id.to_string();
            snapshot.note = phase.label().to_string();
            snapshot.roster.clear();
            snapshot.fetching = 0;
        });
        self.load_roster(generation).await;
        self.spawn_stats(generation);
    }

    fn enter_menu(&mut self) {
        let had_match = self.ctx.take().is_some();
        if let Some(job) = self.stats_job.take() {
            job.abort();
        }
        write(&self.shared.raw_roster).clear();
        self.shared.next_generation();
        self.shared.publish(|snapshot| {
            snapshot.phase = Phase::Menu;
            snapshot.match_id.clear();
            snapshot.roster.clear();
            snapshot.fetching = 0;
            snapshot.note = "in menu".to_string();
        });
        if had_match {
            // A finished match changes rank and history: refresh once, lazily.
            self.spawn_profile_refresh();
        }
    }

    fn go_offline(&mut self, err: &Error) {
        let note = if matches!(err, Error::LockfileMissing { .. }) {
            "waiting for the Valorant client"
        } else {
            "lockfile unreadable"
        };
        self.go_offline_note(note);
    }

    /// Publishes the offline phase with a custom note; the RSO path uses
    /// "not signed in" instead of a lockfile error.
    fn go_offline_note(&mut self, note: &str) {
        if let Some(job) = self.stats_job.take() {
            job.abort();
        }
        self.ctx = None;
        write(&self.shared.raw_roster).clear();
        write(&self.shared.auth).reset();
        self.local_auth = None;
        self.remote_auth = None;
        self.remote_auth_key.clear();
        self.lockfile = None;
        self.shared.publish(|snapshot| {
            snapshot.phase = Phase::Offline;
            snapshot.match_id.clear();
            snapshot.roster.clear();
            snapshot.fetching = 0;
            snapshot.note = note.to_string();
            snapshot.self_puuid.clear();
            snapshot.self_name.clear();
        });
    }

    async fn ensure_auth(&mut self, lockfile: &Lockfile, now: i64) -> Result<()> {
        let key = auth::lockfile_key(lockfile);
        if read(&self.shared.auth).is_ready(&key, now) {
            return self.refresh_remote_auth();
        }
        let Some(local_auth) = self.local_auth.clone() else {
            return Err(Error::NoSession);
        };
        let (session, tokens) =
            auth::refresh(&self.shared.http, lockfile.port, &local_auth, now).await?;
        let name = session.riot_id();
        let puuid = session.puuid.clone();
        write(&self.shared.auth).apply(&key, session, tokens);
        self.shared.publish(|snapshot| {
            snapshot.self_puuid = puuid;
            snapshot.self_name = name;
        });
        self.refresh_remote_auth()
    }

    fn refresh_remote_auth(&mut self) -> Result<()> {
        let (access, entitlements) = {
            let auth = read(&self.shared.auth);
            (
                auth.tokens().access.clone(),
                auth.tokens().entitlements.clone(),
            )
        };
        if access.is_empty() || entitlements.is_empty() {
            return Err(Error::NoSession);
        }
        if self.remote_auth.is_some() && self.remote_auth_key == access {
            return Ok(());
        }
        let version = self.shared.client_version();
        self.remote_auth = Some(RiotAuth::new(&access, &entitlements, &version)?);
        self.remote_auth_key = access;
        Ok(())
    }

    fn riot_auth(&self) -> Result<&RiotAuth> {
        self.remote_auth.as_ref().ok_or(Error::NoSession)
    }

    /// On a 401 the tokens are dropped so the next cycle re-fetches them.
    fn handle_error(&mut self, err: &Error) {
        if err.is_unauthorized() {
            write(&self.shared.auth).expire_tokens();
            if self.shared.auth_source == auth::AuthSource::Rso {
                // The OAuth tokens look fresh locally but Riot rejected them:
                // force the refresh grant on the next cycle.
                crate::rso::expire_tokens(&self.shared);
            }
            self.remote_auth = None;
            self.remote_auth_key.clear();
        }
    }

    fn reset_credentials(&mut self) {
        write(&self.shared.auth).reset();
        self.local_auth = None;
        self.remote_auth = None;
        self.remote_auth_key.clear();
        self.lockfile = None;
        self.ctx = None;
    }

    /// Loads the roster for the current match (one or two requests).
    async fn load_roster(&mut self, generation: u64) {
        let Some(ctx) = self.ctx.as_ref() else {
            return;
        };
        let phase = ctx.phase;
        let match_id = ctx.match_id.clone();
        let Ok(auth) = self.riot_auth().cloned() else {
            return;
        };
        let region = self.shared.region();
        let path = match phase {
            Phase::InMatch => endpoints::path::coregame_match(&match_id),
            _ => endpoints::path::pregame_match(&match_id),
        };
        let value = match self
            .shared
            .http
            .glz_get::<Value>(&region, &path, &auth)
            .await
        {
            Ok(value) => value,
            Err(err) => {
                self.handle_error(&err);
                self.shared
                    .set_note(format!("roster unavailable ({})", err.kind()));
                return;
            }
        };
        if self.shared.generation() != generation {
            return;
        }

        // The lobby payload is also where the mode comes from: `queueID` for
        // everything current, `gameMode`/`ModeID` for the older and in-match
        // shapes. Only an explicit queue id is authoritative: a core-game
        // payload reports `Bomb` for both competitive and unrated, so the mode
        // learned during agent select wins for the rest of the match.
        let detected = crate::modes::detect(&value);
        let mode = if crate::modes::queue_of(&value).is_empty() {
            match self.match_mode.as_ref() {
                Some((id, stored)) if *id == match_id => stored.clone(),
                _ => detected,
            }
        } else {
            self.match_mode = Some((match_id.clone(), detected.clone()));
            detected
        };
        // Logs a registry gap once per queue id, not once per poll.
        self.shared.note_mode(&mode);
        self.shared.publish(|snapshot| {
            snapshot.game_mode = mode.clone();
        });

        let puuid = read(&self.shared.snapshot).self_puuid.clone();
        let mut players = match phase {
            Phase::InMatch => roster::parse_coregame(&value, &puuid),
            _ => roster::parse_pregame(&value, &puuid),
        }
        .unwrap_or_else(|err| {
            self.shared
                .set_note(format!("roster parse failed ({})", err.kind()));
            Vec::new()
        });

        // Pregame hides Riot IDs: resolve every missing one with a single POST.
        let missing = roster::missing_names(&players);
        if !missing.is_empty() {
            match self
                .shared
                .http
                .pd_post::<_, Value>(&region, endpoints::path::NAME_SERVICE, &auth, &missing)
                .await
            {
                Ok(value) => {
                    let names = roster::parse_name_service(&value);
                    roster::apply_names(&mut players, &names);
                    self.shared.cache.put_names(&names, unix_now());
                }
                Err(err) => {
                    self.handle_error(&err);
                    self.shared
                        .set_note(format!("riot id lookup failed ({})", err.kind()));
                }
            }
        }

        if self.shared.generation() != generation {
            return;
        }
        *write(&self.shared.raw_roster) = players;
        if let Some(ctx) = self.ctx.as_mut() {
            ctx.roster_attempts = ctx.roster_attempts.saturating_add(1);
        }
        self.shared.rebuild_roster();
        let note = format!(
            "{} · {} players",
            phase.label(),
            read(&self.shared.raw_roster).len()
        );
        self.shared.set_note(note);
    }

    /// Starts the one-shot stats job for this match.
    fn spawn_stats(&mut self, generation: u64) {
        if let Some(job) = self.stats_job.take() {
            job.abort();
        }
        let Ok(auth) = self.riot_auth().cloned() else {
            return;
        };
        let puuids: Vec<String> = read(&self.shared.raw_roster)
            .iter()
            .map(|player| player.puuid.clone())
            .collect();
        if puuids.is_empty() {
            return;
        }
        let input = StatsInput {
            shared: Arc::clone(&self.shared),
            auth,
            region: self.shared.region(),
            deep: self.shared.settings().deep_stats,
            generation,
        };
        self.stats_job = Some(tokio::spawn(async move {
            fill_players(input, puuids).await;
        }));
    }

    fn spawn_profile_refresh(&mut self) {
        if self
            .profile_job
            .as_ref()
            .is_some_and(|job| !job.is_finished())
        {
            return;
        }
        let shared = Arc::clone(&self.shared);
        self.profile_job = Some(tokio::spawn(async move {
            if let Err(err) = crate::profile::refresh(&shared).await {
                eprintln!("valoradar: profile refresh failed: {err}");
            }
        }));
    }
}

/// Everything a stats job needs, cloned once per job.
#[derive(Clone)]
struct StatsInput {
    shared: Arc<Shared>,
    auth: RiotAuth,
    region: String,
    deep: bool,
    generation: u64,
}

/// Fills the lobby with at most [`STATS_CONCURRENCY`] parallel lookups.
async fn fill_players(input: StatsInput, puuids: Vec<String>) {
    let mut pending = puuids.into_iter();
    let mut set = tokio::task::JoinSet::new();
    loop {
        while set.len() < STATS_CONCURRENCY {
            match pending.next() {
                Some(puuid) => {
                    let input = input.clone();
                    set.spawn(async move { fill_one(input, puuid).await });
                }
                None => break,
            }
        }
        if set.is_empty() {
            return;
        }
        if set.join_next().await.is_some() && input.shared.generation() != input.generation {
            set.shutdown().await;
            return;
        }
    }
}

/// Resolves rank and (optionally) recent performance for one player.
///
/// Each field is fetched at most once per generation, and nothing is requested
/// when the persistent cache is still fresh.
async fn fill_one(input: StatsInput, puuid: String) {
    let shared = Arc::clone(&input.shared);
    if shared.generation() != input.generation {
        return;
    }
    if !shared.claim(input.generation, &puuid) {
        return;
    }
    let now = unix_now();
    let cached = shared.cache.get(&puuid).unwrap_or_default();
    let needs_rank = !cached.rank_fresh(now);
    let needs_recent = input.deep && !cached.recent_fresh(now);

    if needs_rank {
        let path = endpoints::path::mmr_player(&puuid);
        match shared
            .http
            .pd_get::<Value>(&input.region, &path, &input.auth)
            .await
        {
            Ok(value) => {
                let rank = stats::parse_rank(&value);
                shared.cache.put_rank(&puuid, rank, unix_now());
                shared.rebuild_roster();
            }
            Err(err) => {
                shared.set_note(format!("rank lookup failed ({})", err.kind()));
                return;
            }
        }
    }

    if needs_recent && shared.generation() == input.generation {
        if let Some(recent) = fetch_recent(&shared, &input, &puuid).await {
            // An empty aggregate means the history lookup failed or the player
            // has no detail records yet; caching it for six hours would pin the
            // row to dashes, so only real results are persisted.
            if !recent.is_empty() {
                shared.cache.put_recent(&puuid, recent, unix_now());
            }
            shared.rebuild_roster();
        }
    }
}

async fn fetch_recent(
    shared: &Arc<Shared>,
    input: &StatsInput,
    puuid: &str,
) -> Option<RecentStats> {
    let path = endpoints::path::match_history(puuid, RECENT_LEN);
    let value = shared
        .http
        .pd_get::<Value>(&input.region, &path, &input.auth)
        .await
        .ok()?;
    let ids = stats::parse_match_history(&value);
    if ids.is_empty() {
        return None;
    }
    let mut details = Vec::with_capacity(ids.len());
    for (match_id, _) in ids.iter().take(RECENT_LEN) {
        if shared.generation() != input.generation {
            return None;
        }
        let path = endpoints::path::match_details(match_id);
        // Match details live on the player-data host, not the game-state host.
        if let Ok(value) = shared
            .http
            .pd_get::<Value>(&input.region, &path, &input.auth)
            .await
        {
            if let Some(detail) = stats::parse_match_details(&value, puuid) {
                details.push(detail);
            }
        }
    }
    if details.is_empty() {
        None
    } else {
        Some(stats::aggregate(&details, RECENT_LEN))
    }
}

/// Reads `MatchID` from a `/pregame` or `/core-game` player probe.
fn parse_match_ref(value: &Value) -> Option<String> {
    json_str(value, "MatchID").filter(|id| !id.is_empty() && !is_empty_uuid(id))
}

fn is_empty_uuid(id: &str) -> bool {
    id.chars().all(|c| c == '0' || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_match_reference() {
        let value: Value =
            serde_json::from_str(r#"{"Subject":"p","MatchID":"abc","Version":1}"#).unwrap();
        assert_eq!(parse_match_ref(&value).as_deref(), Some("abc"));
    }

    #[test]
    fn ignores_placeholder_match_ids() {
        for raw in [
            r#"{"MatchID":""}"#,
            r#"{"MatchID":"00000000-0000-0000-0000-000000000000"}"#,
            r#"{}"#,
        ] {
            let value: Value = serde_json::from_str(raw).unwrap();
            assert_eq!(parse_match_ref(&value), None, "{raw}");
        }
    }

    #[test]
    fn empty_uuid_detection() {
        assert!(is_empty_uuid("00000000-0000-0000-0000-000000000000"));
        assert!(!is_empty_uuid("00000000-0000-0000-0000-00000000000a"));
    }
}
