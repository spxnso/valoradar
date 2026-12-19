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
//! * [`rso`] - Riot Sign-On auth source (Android; opt-in on desktop).
//! * [`overlay_window`] - the overlay webview, desktop only (stubbed on Android).
//! * [`mock`] - deterministic fake data for `--mock`.
//! * [`updater`] - signed in-app updates from GitHub Releases (desktop only).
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
pub mod overlay_window;
pub mod players;
pub mod profile;
pub mod roster;
pub mod rso;
pub mod settings;
pub mod shared;
pub mod state;
pub mod stats;
pub mod store;
pub mod updater;
pub mod util;
pub mod wire;

use std::sync::Arc;
use std::time::Duration;

use tauri::Manager;

use crate::auth::AuthSource;
use crate::commands::AppState;
use crate::shared::{read, write, Shared, CACHE_FLUSH_INTERVAL_SECS};

/// Builds and runs the desktop app. `mock` enables the fake data driver.
pub fn run(mock: bool) -> Result<(), Box<dyn std::error::Error>> {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_deep_link::init())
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
            commands::set_rso_config,
            commands::rso_login,
            commands::rso_logout,
            commands::set_app_active,
            commands::check_update,
            commands::install_update,
            commands::open_release_link,
        ])
        .setup(move |app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let source = auth_source();
            let shared = Arc::new(Shared::new(
                app.handle().clone(),
                data_dir,
                if mock { "mock" } else { "live" },
                source,
            )?);
            app.manage(AppState(Arc::clone(&shared)));

            // RSO deep link: the browser returns here with the authorization
            // code. Exchanged entirely in Rust; the frontend never sees it.
            if source == AuthSource::Rso {
                register_deep_link(app.handle(), Arc::clone(&shared));
            }

            // No overlay webview at startup: `Shared::apply_overlay` builds it
            // when agent select begins and destroys it again afterwards.

            // Passive scoreboard-key hook: shows the overlay only while the
            // player holds their scoreboard key, and never consumes it.
            hotkey::start(Arc::clone(&shared));
            focus::start(Arc::clone(&shared));

            // In-app updates: the plugin exists only on desktop. One manifest
            // probe per launch (never a timer); mobile reports "store-managed"
            // so the settings card can say so. Mock runs stay offline.
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;
            if !mock {
                tauri::async_runtime::spawn(crate::updater::check_on_startup(app.handle().clone()));
            }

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

/// Android JNI entry point: the generated runtime calls this with no
/// arguments (mock mode comes from the environment, like `main.rs` does on
/// desktop). The macro generates the `start_app` symbol the Tauri CLI
/// validates and the JNI bindings for the configured package name; it reads
/// the `TAURI_ANDROID_PACKAGE_NAME_*` vars tauri-build sets for Android
/// targets, which is why the item is cfg-gated.
#[cfg(target_os = "android")]
#[tauri::mobile_entry_point]
pub fn android_main() {
    let mock = std::env::var("VALORADAR_MOCK").is_ok_and(|v| v == "1");
    if let Err(err) = run(mock) {
        eprintln!("valoradar: failed to start: {err}");
    }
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

/// Picks the credential source: Riot Sign-On on Android, the local lockfile
/// elsewhere. `VALORADAR_AUTH=rso|lockfile` overrides the default, which lets
/// the RSO flow be exercised on desktop without an Android device.
fn auth_source() -> AuthSource {
    match std::env::var("VALORADAR_AUTH").as_deref() {
        Ok("rso") => AuthSource::Rso,
        Ok("lockfile") => AuthSource::Lockfile,
        _ if cfg!(target_os = "android") => AuthSource::Rso,
        _ => AuthSource::Lockfile,
    }
}

/// Registers the RSO deep-link handler. The plugin delivers the redirect URL;
/// the authorization code is exchanged in Rust and never reaches the frontend.
fn register_deep_link(app: &tauri::AppHandle, shared: Arc<Shared>) {
    use tauri_plugin_deep_link::DeepLinkExt;

    // Warm start: the plugin emits one event per opened URL.
    app.deep_link().on_open_url({
        let shared = Arc::clone(&shared);
        move |event| {
            for url in event.urls() {
                spawn_callback(Arc::clone(&shared), url.to_string());
            }
        }
    });
    // Cold start: the app was launched by the deep link itself.
    if let Ok(Some(urls)) = app.deep_link().get_current() {
        for url in urls {
            spawn_callback(Arc::clone(&shared), url.to_string());
        }
    }
}

/// Exchanges one deep-link callback URL in the background.
fn spawn_callback(shared: Arc<Shared>, url: String) {
    tauri::async_runtime::spawn(async move {
        if let Err(err) = crate::rso::handle_callback(&shared, &url).await {
            eprintln!("valoradar: rso callback failed: {err}");
        }
    });
}
