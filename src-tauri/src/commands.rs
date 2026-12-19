//! Tauri commands. The frontend is read-only: it never builds a URL, never sees
//! a token, and every value it renders was produced and sanitised in Rust.

use std::sync::Arc;

use tauri::{Manager, State};

use crate::endpoints;
use crate::error::Error;
use crate::gamedata::GameData;
use crate::players::{DirectoryEntry, PlayerProfile};
use crate::profile;
use crate::settings::Settings;
use crate::shared::{read, write, Diagnostics, Meta, Profile, RegionOption, Shared, Snapshot};

/// Managed state wrapper.
pub struct AppState(pub Arc<Shared>);

impl AppState {
    /// Accessor used by the setup hook and the exit handler.
    pub fn shared(&self) -> Arc<Shared> {
        Arc::clone(&self.0)
    }
}

/// Current snapshot (used on mount; updates arrive as events).
#[tauri::command]
pub async fn get_snapshot(state: State<'_, AppState>) -> Result<Snapshot, String> {
    Ok(state.0.snapshot())
}

/// Current own profile.
#[tauri::command]
pub async fn get_profile(state: State<'_, AppState>) -> Result<Profile, String> {
    Ok(state.0.profile())
}

/// Forces a profile refresh (manual refresh button).
#[tauri::command]
pub async fn refresh_profile(state: State<'_, AppState>) -> Result<Profile, String> {
    let shared = state.shared();
    if shared.mode == "mock" {
        crate::mock::publish_profile(&shared);
        crate::mock::seed_all(&shared);
        shared.rebuild_roster();
        return Ok(shared.profile());
    }
    match profile::refresh(&shared).await {
        Ok(()) => Ok(shared.profile()),
        Err(err) => Err(err.kind().to_string()),
    }
}

/// Static lookup tables: agents, maps, tiers and the mode registry.
///
/// Sent once per webview and cached there, so no component has to render
/// `unknown` for an id the CDN already knows.
#[tauri::command]
pub async fn get_game_data(state: State<'_, AppState>) -> Result<GameData, String> {
    Ok(crate::gamedata::game_data(&state.0.assets()))
}

/// Another player's profile page.
#[tauri::command]
pub async fn get_player_profile(
    puuid: String,
    state: State<'_, AppState>,
) -> Result<PlayerProfile, String> {
    crate::players::fetch(&state.shared(), &puuid).await
}

/// Riot ID search over the players Valoradar has seen.
#[tauri::command]
pub async fn search_players(
    query: String,
    state: State<'_, AppState>,
) -> Result<Vec<DirectoryEntry>, String> {
    Ok(crate::players::search(&state.shared(), &query, 12))
}

/// One finished match: both teams, every player.
#[tauri::command]
pub async fn get_match(
    match_id: String,
    state: State<'_, AppState>,
) -> Result<crate::matches::MatchView, String> {
    Ok(crate::matches::load(&state.shared(), &match_id).await?.view)
}

/// Global lookup by Riot ID in a region.
///
/// Falls back to the local directory when no community key is configured, so a
/// player the app has already seen still opens without one.
#[tauri::command]
pub async fn lookup_player(
    region: String,
    name: String,
    tag: String,
    state: State<'_, AppState>,
) -> Result<PlayerProfile, String> {
    let shared = state.shared();
    let own = shared.profile();
    if !own.puuid.is_empty()
        && own.name.eq_ignore_ascii_case(name.trim())
        && own.tag.eq_ignore_ascii_case(tag.trim())
    {
        return crate::players::self_profile(&shared);
    }
    if shared.mode != "mock" && shared.henrik_key().is_empty() {
        // No key: the local cache is all we have, and saying so is better than
        // a generic failure.
        let found = crate::players::search(&shared, &format!("{name}#{tag}"), 1);
        if let Some(entry) = found.into_iter().next() {
            return crate::players::fetch(&shared, &entry.puuid).await;
        }
        return Err("no-key".to_string());
    }
    crate::players::fetch_external(&shared, &region, &name, &tag).await
}

/// Stores (or clears) the community-API key.
#[tauri::command]
pub async fn set_api_key(key: String, state: State<'_, AppState>) -> Result<Meta, String> {
    let shared = state.shared();
    let key = key.trim().to_string();
    if !key.is_empty() && !crate::henrik::key_looks_valid(&key) {
        return Err("bad-key-format".to_string());
    }
    shared
        .set_henrik_key(&key)
        .map_err(|err| err.kind().to_string())?;
    get_meta(state).await
}

/// Storefront for the current rotation: four daily offers, the featured bundle
/// and the Night Market (absent outside an event).
///
/// `force` skips the on-disk cache (manual refresh); without it a rotation that
/// is still running costs zero requests.
#[tauri::command]
pub async fn get_store(
    force: bool,
    state: State<'_, AppState>,
) -> Result<crate::store::StoreView, String> {
    crate::store::load(&state.shared(), force)
        .await
        .map_err(|err| err.kind().to_string())
}

/// Current settings.
#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    Ok(state.0.settings())
}

/// Applies and persists new settings.
#[tauri::command]
pub async fn set_settings(
    settings: Settings,
    state: State<'_, AppState>,
) -> Result<Settings, String> {
    let shared = state.shared();
    let settings = settings.sanitized();
    let previous = shared.settings();
    *write(&shared.settings) = settings.clone();
    if let Err(err) = crate::settings::save(&shared.data_dir.join("settings.json"), &settings) {
        eprintln!("valoradar: settings save failed: {err}");
        return Err(err.kind().to_string());
    }
    if previous.region_changed(&settings) {
        // Remote tokens are region agnostic but cached rosters are not.
        write(&shared.auth).expire_tokens();
        shared.publish(|snapshot| {
            snapshot.roster.clear();
            snapshot.note = "region changed".to_string();
        });
        shared.rebuild_roster();
    }
    // Re-point the passive hook at the (validated) key before re-applying.
    shared.apply_hotkey(&settings.overlay_hotkey);
    shared.invalidate_overlay();
    shared.apply_overlay();
    Ok(settings)
}

/// Region list and build information for the settings screen.
#[tauri::command]
pub async fn get_meta(state: State<'_, AppState>) -> Result<Meta, String> {
    let settings = state.0.settings();
    Ok(Meta {
        regions: endpoints::REGIONS
            .iter()
            .map(|region| RegionOption {
                id: region.id.to_string(),
                label: region.label.to_string(),
            })
            .collect(),
        region: settings.region,
        mode: state.0.mode.to_string(),
        // Mock mode seeds a key on a fresh profile, so this reads the same in
        // both modes and "cleared" is honestly reported.
        henrik_configured: !state.0.henrik_key().is_empty(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        auth_method: state.0.auth_source.label().to_string(),
        rso_configured: crate::rso::status(&state.0).0,
    })
}

/// Request counter, cache size and current poll interval.
#[tauri::command]
pub async fn get_diagnostics(state: State<'_, AppState>) -> Result<Diagnostics, String> {
    Ok(state.0.diagnostics())
}

/// Whether the panel is currently on screen.
///
/// The overlay window reads this once on mount: the visibility event is a
/// one-shot, so a webview that loads after the show would never see it.
#[tauri::command]
pub async fn get_overlay_visible(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(state.shared().is_overlay_shown())
}

/// Persists where the user dragged the overlay.
///
/// The panel reports its top-left corner; Rust turns that back into the
/// top/right margins the layout expects, so the position survives resolution
/// changes and is clamped under the kill feed again on the next show.
#[tauri::command]
pub async fn save_overlay_position(state: State<'_, AppState>) -> Result<(), String> {
    let shared = state.shared();
    let Some(window) = shared.app.get_webview_window(crate::shared::OVERLAY_LABEL) else {
        return Ok(());
    };
    let (Ok(position), Ok(Some(monitor))) = (window.outer_position(), window.primary_monitor())
    else {
        return Ok(());
    };
    let scale = monitor.scale_factor();
    let screen = monitor.size();
    let origin = monitor.position();
    let top = (f64::from(position.y - origin.y) / scale).round().max(0.0) as u32;
    let right = (f64::from(screen.width) / scale
        - f64::from(position.x - origin.x) / scale
        - crate::overlay_ui::PANEL_WIDTH)
        .round()
        .max(0.0) as u32;
    shared.set_overlay_margins(top, right);
    Ok(())
}

/// Tears the overlay webview down; used by the "hide overlay" control.
#[tauri::command]
pub async fn hide_overlay(state: State<'_, AppState>) -> Result<(), String> {
    let shared = state.shared();
    shared.teardown_overlay();
    Ok(())
}

/// Flushes the persistent cache to disk (called on window close).
#[tauri::command]
pub async fn flush_cache(state: State<'_, AppState>) -> Result<(), String> {
    let shared = state.shared();
    shared
        .cache
        .flush(crate::util::unix_now())
        .map_err(|err| err.kind().to_string())
}

/// Stores the RSO client configuration (write-only: the secret never leaves
/// Rust and is never returned). Answers with the refreshed meta.
#[tauri::command]
pub async fn set_rso_config(
    client_id: String,
    client_secret: String,
    redirect_uri: String,
    state: State<'_, AppState>,
) -> Result<Meta, String> {
    let shared = state.shared();
    crate::rso::set_config(&shared, &client_id, &client_secret, &redirect_uri)
        .map_err(|err| err.kind().to_string())?;
    get_meta(state).await
}

/// Starts the Riot Sign-On login: builds the authorize URL and opens it in
/// the system browser. The deep link delivers the callback back to Rust.
#[tauri::command]
pub async fn rso_login(state: State<'_, AppState>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;

    let shared = state.shared();
    let url = crate::rso::begin_login(&shared).map_err(|err| err.kind().to_string())?;
    shared
        .app
        .opener()
        .open_url(url, None::<String>)
        .map_err(|err| format!("opener: {err}"))?;
    Ok(())
}

/// Signs out of Riot Sign-On and drops the persisted session.
#[tauri::command]
pub async fn rso_logout(state: State<'_, AppState>) -> Result<(), String> {
    crate::rso::sign_out(&state.shared());
    Ok(())
}

/// Reports whether the app is in the foreground; the Android engine pauses
/// polling while it is not (the desktop engine ignores this flag).
#[tauri::command]
pub async fn set_app_active(active: bool, state: State<'_, AppState>) -> Result<(), String> {
    state.0.set_active(active);
    Ok(())
}

/// Update check. Mock runs answer from [`crate::updater::mock_status`] so
/// `--mock` stays offline; mobile builds report "managed by the store".
#[tauri::command]
pub async fn check_update(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<crate::updater::UpdateStatus, String> {
    if state.0.mode == "mock" {
        return Ok(crate::updater::mock_status(&app));
    }
    crate::updater::check(&app)
        .await
        .map_err(|err| err.kind().to_string())
}

/// Downloads and stages the available update; progress arrives as events.
/// No-op in mock mode and on mobile.
#[tauri::command]
pub async fn install_update(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if state.0.mode == "mock" {
        return Ok(());
    }
    crate::updater::install(&app)
        .await
        .map_err(|err| err.kind().to_string())
}

/// Opens a link from the rendered release notes in the system browser.
/// Rust allowlists the host ([`crate::updater::open_release_link`]) — the
/// frontend never opens arbitrary URLs from remote markdown.
#[tauri::command]
pub async fn open_release_link(app: tauri::AppHandle, url: String) -> Result<(), String> {
    crate::updater::open_release_link(&app, &url).map_err(|err| err.kind().to_string())
}

/// Runs the profile refresh once and reports whether it succeeded.
pub async fn refresh_once(shared: &Arc<Shared>) -> Result<(), Error> {
    profile::refresh(shared).await
}

/// Convenience used by the mock driver and tests: re-read the raw roster.
pub fn current_roster_len(shared: &Shared) -> usize {
    read(&shared.raw_roster).len()
}
