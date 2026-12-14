//! Shared application state: the snapshot pushed to the frontend, the profile,
//! settings, assets and the persistent cache.
//!
//! # Re-render contract
//! The Rust side owns the truth. A snapshot is emitted **only** when its content
//! actually changed (`PartialEq` on the whole struct), and every snapshot carries
//! a monotonically increasing `revision`. The frontend uses the revision to drop
//! duplicate events, which keeps the overlay free of re-render storms while the
//! engine polls every few seconds.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::webview::WebviewWindowBuilder;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow};

use crate::assets::Assets;
use crate::auth::AuthState;
use crate::cache::Cache;
use crate::http::Http;
use crate::overlay_ui;
use crate::roster::RosterPlayer;
use crate::settings;
use crate::settings::Settings;
use crate::stats::{RankInfo, RecentStats, RrPoint};
use crate::util::{round_one, unix_now};

/// Event carrying a [`Snapshot`].
pub const SNAPSHOT_EVENT: &str = "valoradar://snapshot";
/// Event carrying a [`Profile`].
pub const PROFILE_EVENT: &str = "valoradar://profile";
/// Event telling the overlay whether the panel should be on screen. Carries a
/// `bool`: `true` on key down, `false` when the key is released.
pub const OVERLAY_VISIBILITY_EVENT: &str = "valoradar://overlay-visibility";

/// How often the cache file is written while the app runs.
pub const CACHE_FLUSH_INTERVAL_SECS: u64 = 30;

/// Label of the overlay webview window.
pub const OVERLAY_LABEL: &str = "overlay";
/// Route the overlay webview loads.
const OVERLAY_ROUTE: &str = "index.html#/overlay";

/// Coarse game phase; the only thing the overlay visibility depends on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Valorant is not running (lockfile missing).
    #[default]
    Offline,
    /// Client running, no match.
    Menu,
    /// Agent select for `match_id`.
    AgentSelect,
    /// Live match for `match_id`.
    InMatch,
}

impl Phase {
    /// True when the overlay should be displayed.
    pub fn is_gameplay(self) -> bool {
        matches!(self, Self::AgentSelect | Self::InMatch)
    }

    /// Lower-case label for the dashboard.
    pub fn label(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::Menu => "menu",
            Self::AgentSelect => "agent select",
            Self::InMatch => "in match",
        }
    }
}

/// One player row as rendered by the overlay.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerView {
    /// PUUID.
    pub puuid: String,
    /// Riot ID name (empty when unresolved).
    pub name: String,
    /// Riot ID tag.
    pub tag: String,
    /// True when Riot hides this player's Riot ID.
    pub incognito: bool,
    /// Own team.
    pub ally: bool,
    /// Agent uuid as Riot sent it (resolved again if assets arrive late).
    pub agent_id: String,
    /// Agent display name.
    pub agent: String,
    /// Agent portrait URL.
    pub agent_icon: String,
    /// Account level, `None` when hidden.
    pub level: Option<i64>,
    /// Tier index (0 = unranked).
    pub rank_tier: i64,
    /// Rank name, "" when unknown.
    pub rank_name: String,
    /// Rank badge URL.
    pub rank_icon: String,
    /// Rank accent colour.
    pub rank_color: String,
    /// Highest tier reached.
    pub peak_name: String,
    /// Ranked rating, `None` when the player has no rank this act.
    pub rr: Option<i64>,
    /// RR of the last game, `None` when unknown.
    pub rr_delta: Option<i64>,
    /// K/D of the recent games, `None` without data.
    pub kd: Option<f64>,
    /// Win rate percentage of the recent games, `None` without a win condition.
    pub win_rate: Option<f64>,
    /// Headshot percentage, `None` without shot data.
    pub hs_pct: Option<f64>,
    /// Kills over the recent games.
    pub kills: u32,
    /// Deaths over the recent games.
    pub deaths: u32,
    /// Assists over the recent games.
    pub assists: u32,
    /// Number of matches the aggregate covers.
    pub matches: u32,
    /// Party uuid, "" when Riot does not expose one (pregame).
    pub party_id: String,
    /// True when the rank block is known (independent of K/D availability).
    pub known: bool,
    /// True for the local player.
    pub is_self: bool,
}

/// Everything the overlay needs, pushed as one event.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Monotonic change counter.
    pub revision: u64,
    /// Current phase.
    pub phase: Phase,
    /// `live` or `mock`.
    pub mode: String,
    /// Short human readable status (shown in the dashboard).
    pub note: String,
    /// Current match id, empty when none.
    pub match_id: String,
    /// Own PUUID (empty in mock).
    pub self_puuid: String,
    /// Own Riot ID.
    pub self_name: String,
    /// Players, allies first.
    pub roster: Vec<PlayerView>,
    /// Players whose stats are still being fetched.
    pub fetching: u32,
    /// Game mode of the current lobby: name, ranking and column set.
    pub game_mode: crate::modes::ModeInfo,
    /// Unix seconds of the last change.
    pub updated_at: i64,
}

impl Snapshot {
    /// True when all ten players have been resolved.
    pub fn roster_complete(&self) -> bool {
        self.roster.len() >= 10
    }
}

/// One row of the dashboard match history.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MatchRow {
    /// Match id.
    pub match_id: String,
    /// Raw map id, kept so a late asset load can re-resolve the name.
    pub map_id: String,
    /// Map display name.
    pub map: String,
    /// Map splash URL.
    pub map_splash: String,
    /// Queue id.
    pub queue: String,
    /// Mode display name from the registry.
    pub mode: String,
    /// Agent uuid, kept for the same reason as `map_id`.
    pub agent_id: String,
    /// Agent display name.
    pub agent: String,
    /// Agent portrait URL.
    pub agent_icon: String,
    /// Result: `win`, `loss` or `none` for modes without a winner.
    pub outcome: String,
    /// Kills.
    pub kills: u32,
    /// Deaths.
    pub deaths: u32,
    /// Assists.
    pub assists: u32,
    /// K/D.
    pub kd: f64,
    /// Headshot percentage, `None` without shot data.
    pub hs_pct: Option<f64>,
    /// Round score, e.g. `13-9`; empty in score modes.
    pub score: String,
    /// Match start, unix seconds.
    pub started_at: i64,
    /// RR change for this match, `None` when the match was unranked.
    pub rr_delta: Option<i64>,
    /// Tier after this match (0 when unknown).
    pub rank_tier: i64,
}

/// Own profile for the dashboard.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// Own PUUID.
    pub puuid: String,
    /// Own name.
    pub name: String,
    /// Own tag.
    pub tag: String,
    /// Account level, `None` when hidden.
    pub level: Option<i64>,
    /// Rank name.
    pub rank_name: String,
    /// Rank badge URL.
    pub rank_icon: String,
    /// Rank accent colour.
    pub rank_color: String,
    /// Tier index (0 = unranked).
    pub rank_tier: i64,
    /// Ranked rating, `None` when the player has no rank this act.
    pub rr: Option<i64>,
    /// RR change of the last game, `None` when unknown.
    pub rr_delta: Option<i64>,
    /// Peak rank name.
    pub peak_name: String,
    /// Season wins.
    pub wins: i64,
    /// K/D over the recent games.
    pub kd: Option<f64>,
    /// Win rate over the recent games.
    pub win_rate: Option<f64>,
    /// Headshot percentage over the recent games.
    pub hs_pct: Option<f64>,
    /// Peak tier index, from the seasonal ladder in the MMR payload.
    pub peak_tier: i64,
    /// Peak badge URL.
    pub peak_icon: String,
    /// Peak badge colour.
    pub peak_color: String,
    /// Player card hero art (wide art, the profile backdrop).
    pub card: String,
    /// Player card avatar (small art).
    pub card_small: String,
    /// Most played agents.
    pub agents: Vec<crate::players::AgentStat>,
    /// Most played maps.
    pub maps: Vec<crate::players::MapStat>,
    /// Deadliest weapons, from the per-kill weapon data of the stored matches.
    pub weapons: Vec<crate::players::WeaponStat>,
    /// RR history, oldest first.
    pub rr_history: Vec<RrPoint>,
    /// Recent matches, newest first.
    pub matches: Vec<MatchRow>,
    /// Unix seconds of the last successful refresh.
    pub updated_at: i64,
    /// True while a refresh is running.
    pub refreshing: bool,
    /// Last error, empty when the last refresh succeeded.
    pub error: String,
}

/// Diagnostic values shown at the bottom of the dashboard.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    /// `live` or `mock`.
    pub mode: String,
    /// Current phase.
    pub phase: Phase,
    /// HTTP requests issued since start.
    pub requests: u64,
    /// Cached players.
    pub cache_entries: usize,
    /// True when agents/tiers are loaded.
    pub assets_ready: bool,
    /// Client version sent to Riot.
    pub client_version: String,
    /// Current status note.
    pub note: String,
    /// Current poll interval in milliseconds.
    pub poll_ms: u64,
    /// Seconds since start.
    pub uptime_secs: i64,
    /// Scoreboard key the overlay is bound to.
    pub hotkey: String,
    /// True while the panel is on screen (scoreboard key held).
    pub overlay_visible: bool,
    /// True while the game window owns the foreground (the overlay gate).
    pub game_focused: bool,
    /// Non-fatal asset fetch problems.
    pub asset_errors: Vec<String>,
}

/// Process-wide state shared by the engine, the mock driver and the commands.
pub struct Shared {
    /// App handle, used to emit events and manage the overlay window.
    pub app: AppHandle,
    /// Directory for cache/settings/assets.
    pub data_dir: PathBuf,
    /// `live` or `mock`.
    pub mode: &'static str,
    /// Pooled HTTP clients.
    pub http: Http,
    /// Static assets.
    pub assets: RwLock<Assets>,
    /// Persistent player cache.
    pub cache: Cache,
    /// User settings.
    pub settings: RwLock<Settings>,
    /// Current snapshot.
    pub snapshot: RwLock<Snapshot>,
    /// Own profile.
    pub profile: RwLock<Profile>,
    /// Short-lived cache of other players' profile pages, keyed by PUUID.
    pub player_profiles: RwLock<HashMap<String, crate::players::PlayerProfile>>,
    /// Credentials.
    pub auth: RwLock<AuthState>,
    /// Raw roster of the current phase.
    pub raw_roster: RwLock<Vec<RosterPlayer>>,
    /// Generation of the current match; stats jobs from older generations stop.
    pub generation: AtomicU64,
    /// PUUIDs already attempted in the current generation.
    pub attempted: Mutex<HashSet<String>>,
    /// The overlay window exists for the current phase.
    pub overlay_active: AtomicBool,
    /// The overlay window is on screen right now.
    pub overlay_shown: AtomicBool,
    /// True while the scoreboard key is held down.
    pub hotkey_down: AtomicBool,
    /// Row count the overlay geometry was last computed for.
    pub overlay_rows: AtomicUsize,
    /// 1-based index of the configured scoreboard key in `hotkey::BINDINGS`.
    pub hotkey_target: AtomicU32,
    /// Client version for `X-Riot-ClientVersion`.
    pub client_version: RwLock<String>,
    /// Asset fetch problems.
    pub asset_errors: RwLock<Vec<String>>,
    /// API key for the optional community stats API (empty = disabled).
    pub henrik_key: RwLock<String>,
    /// Reply cache of that API, persisted on every successful read.
    pub henrik_cache: Mutex<crate::henrik::ReplyCache>,
    /// Unix seconds when the process started.
    pub started_at: i64,
    /// Serialises snapshot mutations coming from several tasks.
    publish_lock: Mutex<()>,
}

impl Shared {
    /// Builds the shared state. `mode` is `live` or `mock`.
    pub fn new(
        app: AppHandle,
        data_dir: PathBuf,
        mode: &'static str,
    ) -> crate::error::Result<Self> {
        let cache = Cache::load(data_dir.join("players.json"));
        let mut assets =
            crate::assets::load_cache(&data_dir.join("assets.json")).unwrap_or_default();
        if assets.agents.is_empty() {
            // Offline-capable: a small built-in table keeps agent names/icons
            // available when the CDN has never been reached.
            assets.agents = crate::assets::fallback_agents();
        }
        let settings = crate::settings::load(&data_dir.join("settings.json"));
        let hotkey_target = crate::hotkey::target(&settings.overlay_hotkey);
        let client_version = if assets.client_version.is_empty() {
            crate::endpoints::CLIENT_VERSION_FALLBACK.to_string()
        } else {
            assets.client_version.clone()
        };
        // Mock mode pretends a community-API key is installed on a fresh profile,
        // in memory only: the keyed paths stay exercised without writing a fake
        // secret to disk. Once `henrik.json` exists — including when the user
        // cleared the key — the stored value wins, so `no-key` stays reachable.
        let key_on_disk = data_dir.join(crate::henrik::KEY_FILE).exists();
        let stored_key = crate::henrik::load_key(&data_dir);
        let henrik_key = if mode == "mock" && !key_on_disk {
            "mock-key".to_string()
        } else {
            stored_key
        };
        let henrik_cache =
            crate::henrik::ReplyCache::load(&data_dir.join(crate::henrik::CACHE_FILE));
        Ok(Self {
            app,
            data_dir,
            mode,
            http: Http::new()?,
            assets: RwLock::new(assets),
            cache,
            settings: RwLock::new(settings),
            snapshot: RwLock::new(Snapshot {
                mode: mode.to_string(),
                phase: Phase::Offline,
                note: "starting".to_string(),
                updated_at: unix_now(),
                ..Snapshot::default()
            }),
            profile: RwLock::new(Profile::default()),
            player_profiles: RwLock::new(HashMap::new()),
            auth: RwLock::new(AuthState::default()),
            raw_roster: RwLock::new(Vec::new()),
            generation: AtomicU64::new(0),
            attempted: Mutex::new(HashSet::new()),
            overlay_active: AtomicBool::new(false),
            overlay_shown: AtomicBool::new(false),
            hotkey_down: AtomicBool::new(false),
            overlay_rows: AtomicUsize::new(0),
            hotkey_target: AtomicU32::new(hotkey_target),
            client_version: RwLock::new(client_version),
            asset_errors: RwLock::new(Vec::new()),
            henrik_key: RwLock::new(henrik_key),
            henrik_cache: Mutex::new(henrik_cache),
            started_at: unix_now(),
            publish_lock: Mutex::new(()),
        })
    }

    /// Current snapshot clone.
    pub fn snapshot(&self) -> Snapshot {
        read(&self.snapshot).clone()
    }

    /// Current settings clone.
    pub fn settings(&self) -> Settings {
        read(&self.settings).clone()
    }

    /// Current region id (cloned to keep borrows short in the polling loop).
    pub fn region(&self) -> String {
        read(&self.settings).region.clone()
    }

    /// Current profile clone.
    pub fn profile(&self) -> Profile {
        read(&self.profile).clone()
    }

    /// Current assets clone (small: ~30 agents, 26 tiers).
    pub fn assets(&self) -> Assets {
        read(&self.assets).clone()
    }

    /// Client version used for remote calls.
    pub fn client_version(&self) -> String {
        read(&self.client_version).clone()
    }

    /// Sets the client version (after an asset refresh).
    pub fn set_client_version(&self, version: String) {
        *write(&self.client_version) = version.clone();
        if let Ok(mut assets) = self.assets.write() {
            assets.client_version = version;
        }
    }

    /// Current community-API key (empty when the user never added one).
    pub fn henrik_key(&self) -> String {
        read(&self.henrik_key).clone()
    }

    /// Replaces and persists the key.
    pub fn set_henrik_key(&self, key: &str) -> crate::error::Result<()> {
        crate::henrik::save_key(&self.data_dir, key)?;
        *write(&self.henrik_key) = key.trim().to_string();
        // A different key means a different quota: drop the cached replies so
        // the next lookup is answered by the server, not by stale data.
        if let Ok(mut cache) = self.henrik_cache.lock() {
            cache.entries.clear();
            cache.save(&self.data_dir.join(crate::henrik::CACHE_FILE));
        }
        Ok(())
    }

    /// Reads a cached community-API reply.
    pub fn henrik_cached(
        &self,
        doc: crate::henrik::Doc,
        region: &str,
        name: &str,
        tag: &str,
    ) -> Option<serde_json::Value> {
        let cache = self.henrik_cache.lock().ok()?;
        crate::henrik::peek(&cache, doc, region, name, tag)
    }

    /// Stores a community-API reply and persists the cache.
    pub fn henrik_store(
        &self,
        doc: crate::henrik::Doc,
        region: &str,
        name: &str,
        tag: &str,
        value: serde_json::Value,
    ) {
        if let Ok(mut cache) = self.henrik_cache.lock() {
            cache.put(doc, region, name, tag, value, unix_now());
            cache.save(&self.data_dir.join(crate::henrik::CACHE_FILE));
        }
    }

    /// Poll interval for the current phase.
    pub fn poll_interval_ms(&self) -> u64 {
        let settings = self.settings();
        match read(&self.snapshot).phase {
            Phase::AgentSelect => settings.poll_agent_select_ms,
            Phase::InMatch => settings.poll_match_ms,
            Phase::Menu | Phase::Offline => settings.poll_menu_ms,
        }
    }

    /// Reports a queue the mode registry does not know, once per mode change.
    ///
    /// Both drivers call this (the live engine after parsing a lobby, the mock
    /// after picking a queue), so a registry gap shows up in the log whichever
    /// build it appears in — without one `eprintln!` per poll.
    pub fn note_mode(&self, mode: &crate::modes::ModeInfo) {
        // An empty queue means "no signal yet", not a registry gap.
        if mode.known || mode.queue.is_empty() || read(&self.snapshot).game_mode.queue == mode.queue
        {
            return;
        }
        eprintln!(
            "valoradar: unknown queue \"{}\" — falling back to the generic stat set",
            mode.queue
        );
    }

    /// Mutates the snapshot and emits it when anything changed.
    pub fn publish(&self, update: impl FnOnce(&mut Snapshot)) -> bool {
        let _guard = lock(&self.publish_lock);
        let mut current = write(&self.snapshot);
        let mut next = current.clone();
        update(&mut next);
        if next == *current {
            return false;
        }
        next.revision = current.revision.wrapping_add(1);
        next.updated_at = unix_now();
        *current = next.clone();
        drop(current);
        if let Err(err) = self.app.emit(SNAPSHOT_EVENT, &next) {
            eprintln!("valoradar: snapshot emit failed: {err}");
        }
        true
    }

    /// Re-resolves the profile's agent/map/rank assets in place.
    ///
    /// Called when the static data finishes loading after a profile refresh:
    /// no network, no refetch, just the names that were unknown a second ago.
    pub fn remap_profile(&self) {
        let assets = self.assets();
        let mut current = write(&self.profile);
        if current.matches.is_empty() && current.rank_icon.is_empty() {
            return;
        }
        let mut next = current.clone();
        crate::profile::remap(&mut next, &assets);
        if next == *current {
            return;
        }
        *current = next.clone();
        drop(current);
        if let Err(err) = self.app.emit(PROFILE_EVENT, &next) {
            eprintln!("valoradar: profile emit failed: {err}");
        }
    }

    /// Mutates and emits the profile.
    pub fn publish_profile(&self, update: impl FnOnce(&mut Profile)) -> bool {
        let mut current = write(&self.profile);
        let mut next = current.clone();
        update(&mut next);
        if next == *current {
            return false;
        }
        *current = next.clone();
        drop(current);
        if let Err(err) = self.app.emit(PROFILE_EVENT, &next) {
            eprintln!("valoradar: profile emit failed: {err}");
        }
        true
    }

    /// Sets the note shown in the dashboard, only emitting on change.
    pub fn set_note(&self, note: impl Into<String>) {
        let note = note.into();
        self.publish(|snapshot| {
            if snapshot.note != note {
                snapshot.note = note;
            }
        });
    }

    /// Registers a new match generation, invalidating in-flight stats jobs.
    pub fn next_generation(&self) -> u64 {
        if let Ok(mut attempted) = self.attempted.lock() {
            attempted.clear();
        }
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Current generation.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Marks a PUUID as attempted for a generation. Returns false when it was
    /// already attempted, which is what guarantees "never fetch twice per match".
    pub fn claim(&self, generation: u64, puuid: &str) -> bool {
        if self.generation() != generation {
            return false;
        }
        let Ok(mut attempted) = self.attempted.lock() else {
            return false;
        };
        if attempted.contains(puuid) {
            return false;
        }
        attempted.insert(puuid.to_string());
        true
    }

    /// Recomputes [`PlayerView`]s from the raw roster, the cache and the assets,
    /// then publishes them. Cheap: ~10 players, no I/O.
    pub fn rebuild_roster(&self) {
        let raw = read(&self.raw_roster).clone();
        if raw.is_empty() {
            self.publish(|snapshot| {
                snapshot.roster.clear();
                snapshot.fetching = 0;
            });
            return;
        }
        let assets = self.assets();
        let now = unix_now();
        let self_puuid = read(&self.snapshot).self_puuid.clone();
        let attempted = self
            .attempted
            .lock()
            .map(|set| set.clone())
            .unwrap_or_default();
        let settings = self.settings();

        let mut views = Vec::with_capacity(raw.len());
        let mut fetching = 0u32;
        for player in &raw {
            let cached = self.cache.get(&player.puuid).unwrap_or_default();
            let rank = cached.rank.clone().filter(|_| cached.rank_fresh(now));
            if rank.is_none() && !attempted.contains(&player.puuid) {
                fetching += 1;
            }
            let recent = cached
                .recent
                .clone()
                .filter(|_| cached.recent_fresh(now) && settings.deep_stats);
            views.push(build_view(player, rank, recent, &assets, &self_puuid));
        }
        self.publish(|snapshot| {
            snapshot.roster = views;
            snapshot.fetching = fetching;
        });
        // A free-for-all lobby grows row by row while the panel is on screen;
        // re-lay it out only when the row count actually changed, so the
        // polling loop never resizes a window it did not have to.
        if self.overlay_active.load(Ordering::SeqCst) && self.overlay_shown.load(Ordering::SeqCst) {
            let rows = read(&self.snapshot).roster.len();
            if rows != self.overlay_rows.load(Ordering::Relaxed) {
                self.place_overlay();
            }
        }
    }

    /// Applies the overlay's visibility for the current phase and key state.
    ///
    /// The webview exists only while a match or agent select is on and the
    /// overlay is enabled; it is created hidden so the first Tab press has
    /// nothing to wait for, shown while the scoreboard key is held and hidden
    /// again the moment it is released. Outside a game it is **destroyed**, not
    /// hidden: a WebView2 instance costs over 100 MB of private memory, so in the
    /// menu Valoradar runs exactly one webview. It is docked under the game's kill
    /// feed before it ever appears, so it never lands on the game's own HUD.
    pub fn apply_overlay(self: &Arc<Self>) {
        let snapshot = self.snapshot();
        let settings = self.settings();
        if !overlay_window_wanted(settings.overlay_enabled, snapshot.phase) {
            self.teardown_overlay();
            return;
        }
        let existed = self.app.get_webview_window(OVERLAY_LABEL).is_some();
        let Some(window) = self.overlay_window() else {
            return;
        };
        self.overlay_active.store(true, Ordering::SeqCst);
        if !existed {
            self.place_overlay();
        }
        // Hold-to-look, and nothing else: no debug mode can leave the panel on
        // screen, because a tracker that covers the game is worse than no
        // tracker at all.
        let visible = overlay_visible(
            self.hotkey_down.load(Ordering::SeqCst),
            snapshot.phase,
            settings.overlay_enabled,
            snapshot.roster.len(),
        );
        if self.overlay_shown.swap(visible, Ordering::SeqCst) == visible {
            return;
        }
        if !visible {
            self.fade_out_overlay();
            return;
        }
        // Geometry can change between presses (resolution, dragged position),
        // so it is re-derived every time the panel is about to appear.
        self.place_overlay();
        if let Err(err) = window.set_ignore_cursor_events(settings.overlay_click_through) {
            eprintln!("valoradar: overlay click-through failed: {err}");
        }
        // Show first, then tell the frontend: the 150 ms fade starts on a window
        // that is already visible instead of being clipped by the show call.
        if let Err(err) = window.show() {
            eprintln!("valoradar: overlay show failed: {err}");
            self.overlay_shown.store(false, Ordering::SeqCst);
            return;
        }
        if let Err(err) = window.emit(OVERLAY_VISIBILITY_EVENT, true) {
            eprintln!("valoradar: overlay show event failed: {err}");
        }
    }

    /// Records a scoreboard-key transition; cheap when nothing changed, since
    /// the hook fires on every repeat of a held key.
    pub fn on_hotkey(self: &Arc<Self>, down: bool) {
        // Only the game may summon the panel. Pressing the scoreboard key in
        // Discord, a browser or on the desktop must do nothing at all — the
        // key is observed system wide, the overlay is not.
        if down && !crate::focus::game_focused() {
            return;
        }
        if self.hotkey_down.swap(down, Ordering::SeqCst) == down {
            return;
        }
        // Called from the low-level keyboard hook, which has ~300 ms before the
        // OS drops it for good. Showing a window can take longer than that on the
        // first press (webview creation), so the hook thread only records the
        // state and posts the work to the main thread. This is also where the
        // window APIs belong: creating a webview off the main thread deadlocks.
        let shared = Arc::clone(self);
        if let Err(err) = self.app.run_on_main_thread(move || shared.apply_overlay()) {
            eprintln!("valoradar: overlay apply dispatch failed: {err}");
        }
    }

    /// Drops the panel the moment the game loses the foreground.
    ///
    /// Called from the Win32 foreground hook, once per window switch. The
    /// window APIs belong on the main thread (same reason as [`Self::on_hotkey`]),
    /// so the hook only records the key state and posts the work.
    pub fn on_focus_lost(self: &Arc<Self>) {
        if !self.overlay_shown.load(Ordering::SeqCst) {
            return;
        }
        // The release event is not guaranteed once the game is in the
        // background: forget the hold so a later re-focus does not resurrect
        // the panel without a fresh press.
        self.hotkey_down.store(false, Ordering::SeqCst);
        let shared = Arc::clone(self);
        if let Err(err) = self.app.run_on_main_thread(move || shared.apply_overlay()) {
            eprintln!("valoradar: focus-loss hide dispatch failed: {err}");
        }
    }

    /// Points the hook at a new key, validating it against the bindable table.
    pub fn apply_hotkey(&self, name: &str) {
        self.hotkey_target
            .store(crate::hotkey::target(name), Ordering::SeqCst);
    }

    /// True while the panel is on screen.
    ///
    /// The overlay webview calls this when it mounts: the "show" event is
    /// emitted once, and a window that is shown before its webview finished
    /// loading would otherwise miss it and stay at `opacity: 0` forever — a
    /// fully transparent panel over the game.
    pub fn is_overlay_shown(&self) -> bool {
        self.overlay_shown.load(Ordering::SeqCst)
    }

    /// Fades the panel out, then hides the window.
    ///
    /// 150 ms is the overlay's only animation. The delay lives here, in Rust, so
    /// the frontend never owns a timer; pressing the key again mid-fade keeps the
    /// window up and reuses it.
    fn fade_out_overlay(self: &Arc<Self>) {
        let Some(window) = self.app.get_webview_window(OVERLAY_LABEL) else {
            return;
        };
        if let Err(err) = window.emit(OVERLAY_VISIBILITY_EVENT, false) {
            eprintln!("valoradar: overlay hide event failed: {err}");
        }
        let shared = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(overlay_ui::FADE_MS)).await;
            if shared.overlay_shown.load(Ordering::SeqCst) {
                return;
            }
            if let Some(window) = shared.app.get_webview_window(OVERLAY_LABEL) {
                if let Err(err) = window.hide() {
                    eprintln!("valoradar: overlay hide failed: {err}");
                }
            }
        });
    }

    /// Drops the webview when the phase leaves the game.
    pub fn teardown_overlay(self: &Arc<Self>) {
        if !self.overlay_active.swap(false, Ordering::SeqCst) {
            return;
        }
        self.overlay_shown.store(false, Ordering::SeqCst);
        if let Some(window) = self.app.get_webview_window(OVERLAY_LABEL) {
            if let Err(err) = window.destroy() {
                eprintln!("valoradar: overlay teardown failed: {err}");
            }
        }
    }

    /// Returns the overlay webview, building it on first use.
    ///
    /// Built in Rust rather than declared in `tauri.conf.json` so it can be
    /// created and dropped per match; the builder repeats the window config
    /// (transparent, frameless, always on top, no focus, never visible before
    /// it is docked).
    fn overlay_window(&self) -> Option<WebviewWindow> {
        if let Some(window) = self.app.get_webview_window(OVERLAY_LABEL) {
            return Some(window);
        }
        let built = WebviewWindowBuilder::new(
            &self.app,
            OVERLAY_LABEL,
            WebviewUrl::App(OVERLAY_ROUTE.into()),
        )
        .title("Valoradar Overlay")
        .inner_size(overlay_ui::PANEL_WIDTH, overlay_ui::natural_height())
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .focused(false)
        .visible(false)
        .build();
        match built {
            Ok(window) => Some(window),
            Err(err) => {
                eprintln!("valoradar: overlay creation failed: {err}");
                None
            }
        }
    }

    /// Docks the panel to the top-right corner, under the kill feed.
    ///
    /// Geometry comes from [`crate::overlay_ui`] (which mirrors
    /// `design-tokens.css`), so the window is exactly as large as the panel and
    /// the panel can never grow into the game's kill feed.
    pub fn place_overlay(&self) {
        let Some(window) = self.app.get_webview_window(OVERLAY_LABEL) else {
            return;
        };
        let Ok(Some(monitor)) = window.primary_monitor() else {
            return;
        };
        let scale = monitor.scale_factor();
        let screen = monitor.size();
        let logical_width = f64::from(screen.width) / scale;
        let logical_height = f64::from(screen.height) / scale;
        let settings = self.settings();
        let snapshot = self.snapshot();
        let placement = overlay_ui::place_for(
            logical_width,
            logical_height,
            settings.overlay_top,
            settings.overlay_right,
            snapshot.game_mode.team_based,
            snapshot.roster.len(),
        );
        self.overlay_rows
            .store(snapshot.roster.len(), Ordering::Relaxed);
        if let Err(err) =
            window.set_size(tauri::LogicalSize::new(placement.width, placement.height))
        {
            eprintln!("valoradar: overlay resize failed: {err}");
        }
        let origin = monitor.position();
        let x = (f64::from(origin.x) + placement.x * scale).round() as i32;
        let y = (f64::from(origin.y) + placement.y * scale).round() as i32;
        if let Err(err) = window.set_position(tauri::PhysicalPosition::new(x, y)) {
            eprintln!("valoradar: overlay positioning failed: {err}");
        }
    }

    /// Stores a dragged position as margins from the screen's top/right edge.
    ///
    /// Called continuously while the user drags, so it only writes when the
    /// rounded values actually changed.
    pub fn set_overlay_margins(&self, top: u32, right: u32) {
        let top = top.min(settings::MAX_OVERLAY_MARGIN);
        let right = right.min(settings::MAX_OVERLAY_MARGIN);
        let updated = {
            let mut current = write(&self.settings);
            if current.overlay_top == top && current.overlay_right == right {
                return;
            }
            current.overlay_top = top;
            current.overlay_right = right;
            current.clone()
        };
        let path = self.data_dir.join("settings.json");
        if let Err(err) = settings::save(&path, &updated) {
            eprintln!("valoradar: settings save failed: {err}");
        }
    }

    /// Resets the overlay state so the next [`Shared::apply_overlay`] re-applies.
    pub fn invalidate_overlay(&self) {
        // Forces the next `apply_overlay` to re-run its transition, so changed
        // settings (click-through, hotkey, margins) are applied immediately.
        self.overlay_shown.store(false, Ordering::SeqCst);
    }

    /// Diagnostics for the dashboard footer.
    pub fn diagnostics(&self) -> Diagnostics {
        let snapshot = self.snapshot();
        let settings = self.settings();
        Diagnostics {
            mode: self.mode.to_string(),
            phase: snapshot.phase,
            requests: self.http.request_count(),
            cache_entries: self.cache.len(),
            assets_ready: read(&self.assets).fetched_at > 0,
            client_version: self.client_version(),
            note: snapshot.note,
            poll_ms: match snapshot.phase {
                Phase::AgentSelect => settings.poll_agent_select_ms,
                Phase::InMatch => settings.poll_match_ms,
                Phase::Menu | Phase::Offline => settings.poll_menu_ms,
            },
            uptime_secs: unix_now() - self.started_at,
            hotkey: settings.overlay_hotkey.clone(),
            // The window state is the truth here: a screenshot run pins the
            // panel open without a key press, and the dashboard should say so.
            overlay_visible: self.overlay_shown.load(Ordering::SeqCst),
            game_focused: crate::focus::game_focused(),
            asset_errors: read(&self.asset_errors).clone(),
        }
    }
}

fn build_view(
    player: &RosterPlayer,
    rank: Option<RankInfo>,
    recent: Option<RecentStats>,
    assets: &Assets,
    self_puuid: &str,
) -> PlayerView {
    let agent = assets.agent(&player.agent);
    let tier = rank
        .as_ref()
        .map(|info| info.tier)
        .filter(|tier| *tier > 0)
        .unwrap_or_default();
    let tier_asset = assets.tier(tier);
    // MMR no longer reports `AccountLevel`; the match payload does.
    let level = rank
        .as_ref()
        .map(|info| info.level)
        .filter(|level| *level > 0)
        .or_else(|| Some(player.level).filter(|level| *level > 0));
    let known = tier > 0;
    let recent = recent.unwrap_or_default();
    PlayerView {
        puuid: player.puuid.clone(),
        name: player.name.clone(),
        tag: player.tag.clone(),
        incognito: player.incognito,
        ally: player.ally,
        agent_id: player.agent.clone(),
        agent: agent.name,
        agent_icon: agent.icon,
        level,
        rank_tier: tier,
        rank_name: if known {
            tier_asset.name
        } else {
            String::new()
        },
        rank_icon: if known {
            tier_asset.icon
        } else {
            String::new()
        },
        rank_color: tier_asset.color,
        peak_name: rank
            .as_ref()
            .map(|info| assets.tier(info.peak).name)
            .unwrap_or_default(),
        rr: rank
            .as_ref()
            .filter(|info| info.rr_known)
            .map(|info| info.rr),
        rr_delta: rank
            .as_ref()
            .filter(|info| info.delta_known && info.delta != 0)
            .map(|info| info.delta),
        kd: recent.kd(),
        win_rate: recent.win_rate(),
        hs_pct: recent.hs_pct(),
        kills: recent.kills,
        deaths: recent.deaths,
        assists: recent.assists,
        matches: recent.matches,
        party_id: player.party_id.clone(),
        known,
        is_self: !self_puuid.is_empty() && player.puuid == self_puuid,
    }
}

/// True when the overlay webview should exist at all for this phase.
///
/// Outside a game there is no window: the WebView2 process would otherwise cost
/// over 100 MB of private memory while the player sits in the menu.
pub fn overlay_window_wanted(enabled: bool, phase: Phase) -> bool {
    enabled && phase.is_gameplay()
}

/// Hold-to-look semantics: the panel is on screen only while the scoreboard key
/// is held, a game is on, and there is something to show.
pub fn overlay_visible(hotkey_down: bool, phase: Phase, enabled: bool, roster_len: usize) -> bool {
    hotkey_down && roster_len > 0 && overlay_window_wanted(enabled, phase)
}

/// Lock helpers that keep working after a poisoned lock instead of panicking.
pub fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// See [`read`].
pub fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// See [`read`].
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Formats a K/D for the UI, keeping one decimal.
pub fn format_kd(kills: u32, deaths: u32) -> f64 {
    if deaths == 0 {
        return f64::from(kills);
    }
    round_one(f64::from(kills) / f64::from(deaths))
}

/// Serialisable settings payload for the settings screen.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    /// Supported regions.
    pub regions: Vec<RegionOption>,
    /// Current region id.
    pub region: String,
    /// `live` or `mock`.
    pub mode: String,
    /// App version.
    pub version: String,
    /// True when a community-API key is stored (global search is on).
    pub henrik_configured: bool,
}

/// One region choice in the settings screen.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionOption {
    /// Region id.
    pub id: String,
    /// Human label.
    pub label: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::Team;

    fn player(puuid: &str, ally: bool) -> RosterPlayer {
        RosterPlayer {
            puuid: puuid.to_string(),
            name: format!("Name{puuid}"),
            tag: "EUW".to_string(),
            team: if ally { Team::Blue } else { Team::Red },
            ally,
            agent: String::new(),
            incognito: false,
            level: 5,
            party_id: String::new(),
            team_label: String::new(),
        }
    }

    #[test]
    fn phase_labels_and_gameplay_flag() {
        assert!(Phase::AgentSelect.is_gameplay());
        assert!(Phase::InMatch.is_gameplay());
        assert!(!Phase::Menu.is_gameplay());
        assert!(!Phase::Offline.is_gameplay());
        assert_eq!(Phase::InMatch.label(), "in match");
        assert_eq!(Phase::default(), Phase::Offline);
    }

    #[test]
    fn player_view_marks_unknown_stats() {
        let assets = Assets::default();
        let view = build_view(&player("p", true), None, None, &assets, "p");
        assert!(view.ally);
        assert!(view.is_self);
        assert!(!view.known);
        assert!(view.rank_name.is_empty());
        assert_eq!(view.level, Some(5), "falls back to the roster level");
        assert_eq!(view.kd, None);
    }

    #[test]
    fn player_view_falls_back_to_the_roster_level() {
        // Riot stopped returning `AccountLevel` from `/mmr`, so a rank without a
        // level must not blank out the level the match payload carried.
        let assets = Assets::default();
        let rank = RankInfo {
            tier: 16,
            rr: 42,
            rr_known: true,
            delta: 0,
            delta_known: false,
            peak: 16,
            wins: 3,
            level: 0,
            queue: "competitive".to_string(),
        };
        let view = build_view(&player("p", false), Some(rank), None, &assets, "other");
        assert_eq!(view.level, Some(5), "roster level kept when MMR has none");
        assert_eq!(view.rank_tier, 16);
    }

    #[test]
    fn player_view_uses_rank_and_recent_stats() {
        let assets = Assets::default();
        let rank = RankInfo {
            tier: 16,
            rr: 42,
            rr_known: true,
            delta: 18,
            delta_known: true,
            peak: 18,
            wins: 3,
            level: 100,
            queue: "competitive".to_string(),
        };
        let recent = RecentStats {
            matches: 5,
            wins: 3,
            losses: 2,
            kills: 80,
            deaths: 60,
            headshots: 40,
            bodyshots: 120,
            legshots: 40,
            assists: 20,
        };
        let view = build_view(
            &player("p", false),
            Some(rank),
            Some(recent),
            &assets,
            "other",
        );
        assert!(view.known);
        assert_eq!(view.rank_tier, 16);
        assert_eq!(view.rank_name, "Platinum 2");
        assert_eq!(view.level, Some(100));
        assert_eq!(view.kd, Some(1.3));
        assert_eq!(view.win_rate, Some(60.0));
        assert_eq!(view.hs_pct, Some(20.0));
        assert_eq!(view.rr, Some(42));
        assert_eq!(view.rr_delta, Some(18));
        assert!(!view.is_self);
    }

    #[test]
    fn format_kd_never_divides_by_zero() {
        assert_eq!(format_kd(10, 0), 10.0);
        assert_eq!(format_kd(10, 4), 2.5);
        assert_eq!(format_kd(0, 0), 0.0);
    }
}

#[cfg(test)]
mod overlay_visibility_tests {
    use super::{overlay_visible, overlay_window_wanted, Phase};

    #[test]
    fn the_overlay_only_shows_while_the_key_is_held() {
        assert!(!overlay_visible(false, Phase::InMatch, true, 10));
        assert!(overlay_visible(true, Phase::InMatch, true, 10));
        assert!(overlay_visible(true, Phase::AgentSelect, true, 10));
    }

    #[test]
    fn the_key_does_nothing_outside_a_game() {
        for phase in [Phase::Offline, Phase::Menu] {
            assert!(!overlay_visible(true, phase, true, 10));
            assert!(!overlay_window_wanted(true, phase));
        }
    }

    #[test]
    fn a_disabled_overlay_never_shows() {
        assert!(!overlay_visible(true, Phase::InMatch, false, 10));
        assert!(!overlay_window_wanted(false, Phase::InMatch));
    }

    #[test]
    fn an_empty_roster_keeps_the_panel_hidden() {
        assert!(!overlay_visible(true, Phase::InMatch, true, 0));
    }
}
