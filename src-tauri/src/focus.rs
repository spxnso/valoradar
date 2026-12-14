//! Foreground-window gate for the overlay.
//!
//! The scoreboard key observation is system wide: without this module, pressing
//! Tab in Discord, in a browser or on the desktop would paint the panel over
//! whatever the player is looking at. The panel may only exist while VALORANT
//! owns the foreground, so
//!
//! * every key press is gated on one Win32 query ([`game_focused`]), and
//! * a `EVENT_SYSTEM_FOREGROUND` hook hides the panel the instant focus moves
//!   away (alt-tab, a notification, clicking another window). The release event
//!   of the key may never arrive once the game loses focus, so waiting for it
//!   would leave the panel stranded on screen.
//!
//! Observation only: `GetForegroundWindow`, `GetWindowTextW` and `GetClassNameW`
//! read two strings from the window manager. No handle is opened, no process
//! memory is read, and nothing is written or sent to the game. This is the one
//! module in the crate allowed to use `unsafe` — every call is a plain Win32
//! getter — and the crate lint keeps it that way (`deny`, not `forbid`).

#![allow(unsafe_code)]

/// Title fragment every VALORANT window carries.
const GAME_TITLE: &str = "VALORANT";
/// Window class fragment of VALORANT's Unreal Engine window.
///
/// The shipped client reports `VALORANTUnrealWindow` (read from a live window on
/// 2026-12-14), while a bare packaged Unreal build reports `UnrealWindow`. Both
/// contain this fragment, so the check is a substring match.
const GAME_CLASS: &str = "UnrealWindow";

/// True when a window title and class belong to the game.
///
/// `VALORANT` is the title; the class carries `UnrealWindow`, which other Unreal
/// titles share, so both have to agree. An empty class — a window that hides it —
/// is accepted on the strength of the title alone.
pub fn is_game_window(title: &str, class: &str) -> bool {
    contains_ignore_case(title, GAME_TITLE)
        && (class.is_empty() || contains_ignore_case(class, GAME_CLASS))
}

/// ASCII case-insensitive `contains`, without allocating.
fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    let needle = needle.as_bytes();
    if needle.is_empty() {
        return true;
    }
    let haystack = haystack.as_bytes();
    if haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|window| {
        window
            .iter()
            .zip(needle)
            .all(|(left, right)| left.eq_ignore_ascii_case(right))
    })
}

#[cfg(windows)]
mod platform {
    use std::sync::{Arc, OnceLock};

    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetMessageW, GetWindowTextW, EVENT_SYSTEM_FOREGROUND,
        MSG, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    };

    use super::is_game_window;
    use crate::shared::Shared;

    /// Instance the foreground hook talks back to. Set once, at startup.
    static HOOK_SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

    /// True while the game window owns the foreground.
    ///
    /// Two stack buffers, no heap allocation: this runs on every scoreboard-key
    /// press, so it has to stay cheap.
    pub fn game_focused() -> bool {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return false;
        }
        is_game_window(&window_text(hwnd), &window_class(hwnd))
    }

    fn window_text(hwnd: HWND) -> String {
        let mut buffer = [0u16; 128];
        let len = unsafe { GetWindowTextW(hwnd, &mut buffer) };
        from_wide(&buffer, len)
    }

    fn window_class(hwnd: HWND) -> String {
        let mut buffer = [0u16; 96];
        let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
        from_wide(&buffer, len)
    }

    fn from_wide(buffer: &[u16], len: i32) -> String {
        if len <= 0 {
            return String::new();
        }
        let len = (len as usize).min(buffer.len());
        String::from_utf16_lossy(&buffer[..len])
    }

    /// `EVENT_SYSTEM_FOREGROUND` callback. Runs on the hook thread with the
    /// message loop below, i.e. exactly once per window switch.
    unsafe extern "system" fn on_foreground(
        _hook: HWINEVENTHOOK,
        _event: u32,
        hwnd: HWND,
        _object: i32,
        _child: i32,
        _thread: u32,
        _time: u32,
    ) {
        if hwnd.0.is_null() {
            return;
        }
        let (title, class) = (window_text(hwnd), window_class(hwnd));
        if is_game_window(&title, &class) {
            return;
        }
        if let Some(shared) = HOOK_SHARED.get() {
            shared.on_focus_lost();
        }
    }

    /// Installs the foreground hook on its own thread.
    ///
    /// Event driven: nothing runs until Windows reports a window switch, so an
    /// idle session still costs zero CPU and zero timers.
    pub fn start(shared: Arc<Shared>) {
        if HOOK_SHARED.set(Arc::clone(&shared)).is_err() {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("valoradar-focus".to_string())
            .spawn(move || unsafe {
                let hook = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(on_foreground),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );
                if hook.is_invalid() {
                    eprintln!("valoradar: foreground hook unavailable");
                    return;
                }
                // `WINEVENT_OUTOFCONTEXT` delivers callbacks through this
                // thread's message queue, so it has to be pumped.
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {}
                let _ = UnhookWinEvent(hook);
            });
        if let Err(err) = spawned {
            eprintln!("valoradar: foreground hook thread failed: {err}");
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use std::sync::Arc;

    use crate::shared::Shared;

    /// Windows-only feature: every other platform lets the panel through.
    pub fn game_focused() -> bool {
        true
    }

    /// No foreground hook outside Windows.
    pub fn start(_shared: Arc<Shared>) {}
}

pub use platform::{game_focused, start};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_window_is_recognised() {
        // What the shipped client actually reports (live window, 2026-12-14).
        assert!(is_game_window("VALORANT", "VALORANTUnrealWindow"));
        assert!(is_game_window("VALORANT", "UnrealWindow"));
        assert!(is_game_window("VALORANT", ""));
        assert!(is_game_window("VALORANT - 13.06", "valorantunrealwindow"));
    }

    #[test]
    fn other_windows_never_match() {
        assert!(!is_game_window("Valoradar", "UnrealWindow"));
        assert!(!is_game_window("Riot Client", "RiotClientMain"));
        assert!(!is_game_window("Discord", "Chrome_WidgetWin_1"));
        assert!(!is_game_window("", "UnrealWindow"));
        // A different Unreal title shares the class but not the name.
        assert!(!is_game_window("Fortnite", "UnrealWindow"));
        // ... and VALORANT in a browser tab is not the game window.
        assert!(!is_game_window(
            "VALORANT patch notes - Chrome",
            "Chrome_WidgetWin_1"
        ));
    }

    #[test]
    fn the_title_match_ignores_case_without_allocating() {
        assert!(contains_ignore_case("valorant", "VALORANT"));
        assert!(contains_ignore_case("VALORANT", "valorant"));
        assert!(contains_ignore_case("xVALORANTx", "valo"));
        assert!(!contains_ignore_case("valor", "valoran"));
        assert!(!contains_ignore_case("", "VALORANT"));
        assert!(contains_ignore_case("anything", ""));
    }
}
