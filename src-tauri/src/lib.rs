//! Valoradar: read-only Valorant live match tracker.
//!
//! # Architecture
//! * [`endpoints`] - every host, port and path in one place.
//! * [`lockfile`] - locate/parse the client lockfile, poll for port changes.
//! * [`auth`] - local session + entitlements tokens, refreshed on expiry.
//! * [`state`] - the adaptive polling engine (offline/menu/agent-select/match).
//! * [`hotkey`] - passive scoreboard-key hook (hold to show, never consumes).
//! * [`focus`] - foreground-window gate: the panel only exists over the game.
//! * [`roster`] - pregame/core-game roster parsing and ally/enemy split.
//! * [`stats`] - rank, RR, K/D and HS% parsing.
//! * [`store`] - daily storefront, featured bundle and Night Market.
//! * [`cache`] - per-PUUID cache with TTL, persisted atomically.
//! * [`profile`] - own profile, RR graph and match history.
//! * [`shared`] - the snapshot pushed to the frontend.
//! * [`mock`] - deterministic fake data for `--mock`.
//!
//! # Safety
//! Passive HTTP only: no process memory access, no injection, no input
//! synthesis, no auto-accept. `unsafe` is forbidden crate-wide.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
// `deny`, not `forbid`: [`focus`] talks to Win32 and opts in with a module-level
// `#![allow(unsafe_code)]`. Every other module stays unsafe-free, and `forbid`
// here would make that single, documented exception impossible.
#![deny(unsafe_code)]

pub mod assets;
pub mod auth;
pub mod cache;
pub mod commands;
pub mod endpoints;
pub mod error;
pub mod focus;
pub mod gamedata;
pub mod henrik;
pub mod hotkey;
pub mod http;
pub mod lockfile;
pub mod matches;
pub mod mock;
pub mod modes;
pub mod overlay_ui;
pub mod players;
pub mod profile;
pub mod roster;
pub mod settings;
pub mod shared;
pub mod state;
pub mod stats;
pub mod store;
pub mod util;
pub mod wire;

use std::sync::Arc;
use std::time::Duration;

use tauri::Manager;

use crate::commands::AppState;
use crate::shared::{read, write, Shared, CACHE_FLUSH_INTERVAL_SECS};

/// Builds and runs the desktop app. `mock` enables the fake data driver.
pub fn run(mock: bool) -> Result<(), Box<dyn std::error::Error>> {
    let builder = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::get_profile,
            commands::refresh_profile,
            commands::get_settings,
            commands::set_settings,
            commands::get_meta,
            commands::get_game_data,
            commands::get_player_profile,
            commands::search_players,
            commands::get_match,
            commands::lookup_player,
            commands::set_api_key,
            commands::get_store,
            commands::get_diagnostics,
            commands::get_overlay_visible,
            commands::hide_overlay,
            commands::save_overlay_position,
            commands::flush_cache,
        ])
        .setup(move |app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let shared = Arc::new(Shared::new(
                app.handle().clone(),
                data_dir,
                if mock { "mock" } else { "live" },
            )?);
            app.manage(AppState(Arc::clone(&shared)));

            // No overlay webview at startup: `Shared::apply_overlay` builds it
            // when agent select begins and destroys it again afterwards.

            // Passive scoreboard-key hook: shows the overlay only while the
            // player holds their scoreboard key, and never consumes it.
            hotkey::start(Arc::clone(&shared));
            focus::start(Arc::clone(&shared));

            tauri::async_runtime::spawn(load_assets(Arc::clone(&shared)));
            if mock {
                tauri::async_runtime::spawn(mock::run(Arc::clone(&shared)));
            } else {
                tauri::async_runtime::spawn(state::run(Arc::clone(&shared)));
            }
            tauri::async_runtime::spawn(flush_cache_periodically(Arc::clone(&shared)));
            Ok(())
        });

    let app = builder.build(tauri::generate_context!())?;
    app.run(|handle, event| {
        if let tauri::RunEvent::Exit = event {
            if let Some(state) = handle.try_state::<AppState>() {
                let shared = state.shared();
                if let Err(err) = shared.cache.flush(util::unix_now()) {
                    eprintln!("valoradar: final cache flush failed: {err}");
                }
            }
        }
    });
    Ok(())
}

/// Loads static assets once, from cache when fresh, from the CDN otherwise.
async fn load_assets(shared: Arc<Shared>) {
    let now = util::unix_now();
    if read(&shared.assets).is_fresh(now) {
        return;
    }
    let fetched = assets::fetch(&shared.http).await;
    {
        let mut errors = write(&shared.asset_errors);
        errors.clear();
        errors.extend(fetched.errors.iter().cloned());
        for error in &fetched.errors {
            eprintln!("valoradar: asset fetch: {error}");
        }
    }
    // Keep cached content for the parts that failed this time.
    let merged = {
        let mut next = fetched.assets;
        let current = read(&shared.assets);
        if next.agents.is_empty() {
            next.agents = current.agents.clone();
        }
        if next.tiers.is_empty() {
            next.tiers = current.tiers.clone();
        }
        if next.maps.is_empty() {
            next.maps = current.maps.clone();
        }
        if next.client_version.is_empty() {
            next.client_version = current.client_version.clone();
        }
        if next.fetched_at == 0 {
            next.fetched_at = current.fetched_at;
        }
        next
    };
    if merged.client_version.is_empty() {
        shared.set_client_version(endpoints::CLIENT_VERSION_FALLBACK.to_string());
    } else {
        shared.set_client_version(merged.client_version.clone());
    }
    let path = shared.data_dir.join("assets.json");
    if let Err(err) = assets::save_cache(&path, &merged) {
        eprintln!("valoradar: asset cache write failed: {err}");
    }
    *write(&shared.assets) = merged;
    // Ranks need the tier ladder, which may have just arrived — and so do the
    // agent portraits, map names and badges of rows built before this point.
    shared.rebuild_roster();
    shared.remap_profile();
}

/// Writes the player cache at most every [`CACHE_FLUSH_INTERVAL_SECS`] seconds.
async fn flush_cache_periodically(shared: Arc<Shared>) {
    loop {
        tokio::time::sleep(Duration::from_secs(CACHE_FLUSH_INTERVAL_SECS)).await;
        if shared.cache.is_dirty() {
            if let Err(err) = shared.cache.flush(util::unix_now()) {
                eprintln!("valoradar: cache flush failed: {err}");
            }
        }
    }
}
