//! Overlay webview management, split by platform like [`crate::focus`].
//!
//! The overlay is a desktop-only feature: a transparent, always-on-top webview
//! docked under the game's kill feed and shown while the scoreboard key is
//! held. Android has no overlay window over another app (and Valorant does not
//! run there), so every entry point is an inert stub on that target and the
//! live roster renders in the dashboard instead. Keeping the window code in
//! this module means `shared.rs` never imports the windowing types that are
//! unavailable on mobile targets.

#[cfg(not(target_os = "android"))]
mod platform {
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::Duration;

    use tauri::webview::WebviewWindowBuilder;
    use tauri::{Emitter, Manager, WebviewUrl, WebviewWindow};

    use crate::overlay_ui;
    use crate::shared::{
        overlay_visible, overlay_window_wanted, Shared, OVERLAY_LABEL, OVERLAY_VISIBILITY_EVENT,
    };

    /// Route the overlay webview loads.
    const OVERLAY_ROUTE: &str = "index.html#/overlay";

    impl Shared {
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
    }
}

#[cfg(target_os = "android")]
mod platform {
    use std::sync::Arc;

    use crate::shared::Shared;

    /// No overlay window exists on Android; the live roster renders in the
    /// dashboard instead. Every entry point is an inert stub so the engine,
    /// the mock driver and the commands compile unchanged.
    impl Shared {
        /// No-op on Android.
        pub fn apply_overlay(self: &Arc<Self>) {}

        /// No-op on Android (no keyboard hook exists either).
        pub fn on_hotkey(self: &Arc<Self>, _down: bool) {}

        /// No-op on Android (no foreground hook exists either).
        pub fn on_focus_lost(self: &Arc<Self>) {}

        /// No-op on Android.
        pub fn teardown_overlay(self: &Arc<Self>) {}

        /// No-op on Android.
        pub fn place_overlay(&self) {}
    }
}
