//! In-app updates, desktop only (the plugin has no mobile backend).
//!
//! The manifest URL lives in [`crate::endpoints`] like every other host and is
//! injected at runtime; the public key lives in `tauri.conf.json` because the
//! plugin requires it there — it only verifies signatures and is safe to
//! commit, while the private half signs releases and never leaves the
//! maintainer's machine or the CI secrets. The frontend receives statuses and
//! progress events, never a URL, and a failed check degrades to "unknown"
//! instead of taking the app down.

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::error::Result;

/// Emitted once per launch with the full update status (available or not).
pub const UPDATE_STATUS_EVENT: &str = "valoradar://update-status";
/// Download progress while an update installs.
pub const UPDATE_PROGRESS_EVENT: &str = "valoradar://update-progress";
/// Emitted when the new build is staged; a restart applies it (passive mode).
pub const UPDATE_INSTALLED_EVENT: &str = "valoradar://update-installed";

/// True when this build updates itself (desktop) rather than through a store.
pub const fn supported() -> bool {
    cfg!(any(target_os = "macos", windows, target_os = "linux"))
}

/// What the dashboard renders about the update state.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    /// False on mobile: those builds update through the distributing store.
    pub supported: bool,
    pub available: bool,
    pub current_version: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub date: Option<String>,
}

/// Download progress payload for [`UPDATE_PROGRESS_EVENT`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// Sample notes for `VALORADAR_MOCK_UPDATE=1`: exercises the update dialog's
/// markdown rendering (headings, bold, lists, links, inline code) offline.
const MOCK_UPDATE_NOTES: &str = "## [9.9.9](https://github.com/spxnso/valoradar/compare/v0.2.1...v9.9.9) (2026-12-19)\n\n### Features\n\n* **dialog:** update prompt with rendered markdown notes ([abc1234](https://github.com/spxnso/valoradar/commit/abc1234))\n\n### Bug Fixes\n\n* **store:** sample fix with `inline code` and *italic text*\n\n---\n\nSee the [full changelog](https://github.com/spxnso/valoradar/blob/main/CHANGELOG.md).\n";

/// Status a mock run reports: supported, current, nothing available. Keeps
/// `--mock` offline while letting the settings card be exercised.
/// `VALORADAR_MOCK_UPDATE=1` instead reports a fake available update with
/// sample markdown notes so the update dialog can be reviewed without a
/// real release.
pub fn mock_status(app: &AppHandle) -> UpdateStatus {
    if std::env::var("VALORADAR_MOCK_UPDATE").is_ok_and(|value| value == "1") {
        return UpdateStatus {
            supported: supported(),
            available: true,
            current_version: app.package_info().version.to_string(),
            version: Some("9.9.9".to_string()),
            notes: Some(MOCK_UPDATE_NOTES.to_string()),
            date: Some("2026-12-19".to_string()),
        };
    }
    UpdateStatus {
        supported: supported(),
        available: false,
        current_version: app.package_info().version.to_string(),
        version: None,
        notes: None,
        date: None,
    }
}

/// True when a release-notes link may be opened: https on the project host
/// only. The notes are remote markdown, so nothing else is followed.
fn allowed_release_host(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    parsed.scheme() == "https" && parsed.host_str() == Some(crate::endpoints::RELEASE_NOTES_HOST)
}

/// Opens a link from the rendered release notes in the system browser.
/// Runs on every platform (the opener plugin has a mobile backend); the
/// allowlist keeps the frontend from opening arbitrary URLs.
pub fn open_release_link(app: &AppHandle, url: &str) -> Result<()> {
    use tauri_plugin_opener::OpenerExt;

    if !allowed_release_host(url) {
        return Err(crate::error::Error::Shape("release link host"));
    }
    app.opener()
        .open_url(url, None::<String>)
        .map_err(|err| crate::error::Error::Update(format!("opener: {err}")))
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
mod imp {
    use super::*;
    use crate::endpoints;
    use crate::error::Error;
    use tauri_plugin_updater::UpdaterExt;

    fn updater_error(err: tauri_plugin_updater::Error) -> Error {
        Error::Update(err.to_string())
    }

    /// One configured updater: the public key comes from `tauri.conf.json`
    /// (the plugin requires it there); the manifest URL is injected from
    /// `endpoints` so no host lives outside that module.
    fn builder(app: &AppHandle) -> Result<tauri_plugin_updater::UpdaterBuilder> {
        let manifest = endpoints::UPDATE_MANIFEST
            .parse::<url::Url>()
            .map_err(|err| Error::Update(format!("bad manifest URL: {err}")))?;
        app.updater_builder()
            .endpoints(vec![manifest])
            .map_err(updater_error)
    }

    /// Checks the manifest once; no update means `available: false`.
    pub async fn check(app: &AppHandle) -> Result<UpdateStatus> {
        let current_version = app.package_info().version.to_string();
        let update = builder(app)?
            .build()
            .map_err(updater_error)?
            .check()
            .await
            .map_err(updater_error)?;
        Ok(match update {
            Some(update) => UpdateStatus {
                supported: true,
                available: true,
                current_version,
                version: Some(update.version),
                notes: update.body,
                date: update.date.map(|date| date.to_string()),
            },
            None => UpdateStatus {
                supported: true,
                available: false,
                current_version,
                version: None,
                notes: None,
                date: None,
            },
        })
    }

    /// Downloads and stages the available update, emitting progress events.
    /// Passive mode applies it on the next launch, so an install never
    /// interrupts a game.
    pub async fn install(app: &AppHandle) -> Result<()> {
        let update = builder(app)?
            .build()
            .map_err(updater_error)?
            .check()
            .await
            .map_err(updater_error)?;
        let Some(update) = update else {
            return Ok(());
        };
        let progress_app = app.clone();
        let finished_app = app.clone();
        let mut downloaded = 0u64;
        update
            .download_and_install(
                move |chunk, total| {
                    downloaded = downloaded.saturating_add(chunk as u64);
                    let _ = progress_app
                        .emit(UPDATE_PROGRESS_EVENT, UpdateProgress { downloaded, total });
                },
                move || {
                    let _ = finished_app.emit(UPDATE_INSTALLED_EVENT, ());
                },
            )
            .await
            .map_err(updater_error)?;
        Ok(())
    }

    /// One shot per launch, never a timer. Failures stay in the log: an
    /// update check must never take the app down or nag the player.
    pub async fn check_on_startup(app: AppHandle) {
        match check(&app).await {
            Ok(status) => {
                if let Err(err) = app.emit(UPDATE_STATUS_EVENT, &status) {
                    eprintln!("valoradar: update status event failed: {err}");
                }
            }
            Err(err) => eprintln!("valoradar: update check failed: {err}"),
        }
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
mod imp {
    use super::*;

    /// Mobile builds update through the store that distributed them.
    pub async fn check(app: &AppHandle) -> Result<UpdateStatus> {
        Ok(UpdateStatus {
            supported: false,
            available: false,
            current_version: app.package_info().version.to_string(),
            version: None,
            notes: None,
            date: None,
        })
    }

    pub async fn install(_app: &AppHandle) -> Result<()> {
        Ok(())
    }

    /// Reports "managed by the store" so the settings card can say so.
    pub async fn check_on_startup(app: AppHandle) {
        let status = UpdateStatus {
            supported: false,
            available: false,
            current_version: app.package_info().version.to_string(),
            version: None,
            notes: None,
            date: None,
        };
        if let Err(err) = app.emit(UPDATE_STATUS_EVENT, &status) {
            eprintln!("valoradar: update status event failed: {err}");
        }
    }
}

pub use imp::{check, check_on_startup, install};

#[cfg(test)]
mod tests {
    use super::allowed_release_host;

    #[test]
    fn release_links_are_allowlisted() {
        assert!(allowed_release_host(
            "https://github.com/spxnso/valoradar/compare/v0.2.0...v0.2.1"
        ));
        assert!(allowed_release_host(
            "https://github.com/spxnso/valoradar/commit/7e37fad"
        ));
        assert!(allowed_release_host(
            "https://github.com/spxnso/valoradar/blob/main/CHANGELOG.md"
        ));
    }

    #[test]
    fn foreign_links_are_refused() {
        assert!(!allowed_release_host("http://github.com/spxnso/valoradar"));
        assert!(!allowed_release_host("https://evil.com/x"));
        assert!(!allowed_release_host("https://github.com.evil.com/x"));
        assert!(!allowed_release_host("https://evil.github.com/x"));
        assert!(!allowed_release_host("javascript:alert(1)"));
        assert!(!allowed_release_host("not a url"));
        assert!(!allowed_release_host(""));
    }
}
