//! Passive scoreboard-key observation for the overlay.
//!
//! The overlay is a hold-to-look panel: it is on screen exactly while the
//! player holds their scoreboard key, and the game keeps both the focus and the
//! key itself. That rules out a registered global hotkey: on Windows
//! `RegisterHotKey` (what `tauri-plugin-global-shortcut` uses through
//! `global-hotkey`) *consumes* the keystroke, so Tab would never reach VALORANT
//! and the game's own scoreboard would stop opening. It also only reports key
//! down, which cannot express "release to hide".
//!
//! `rdev::listen` installs a `WH_KEYBOARD_LL` hook and always returns
//! `CallNextHookEx`, i.e. it observes without consuming: VALORANT still sees
//! every keystroke, we only read the same events. Nothing is sent, no game
//! process is touched and nothing is polled — the callback runs only when a key
//! changes state.
//!
//! Android: rdev has no backend there and a low-level hook would need an
//! accessibility service, so the whole binding table is compiled out and
//! [`start`], [`target`] and [`canonical`] are inert stubs (the overlay does
//! not exist on Android either).

#[cfg(not(target_os = "android"))]
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[cfg(not(target_os = "android"))]
use rdev::{EventType, Key};

use crate::shared::Shared;

/// Canonical name of the default scoreboard key (VALORANT's own binding).
pub const DEFAULT_KEY: &str = "Tab";

/// One bindable key. Modifier pairs share a name, so either side works.
#[cfg(not(target_os = "android"))]
struct Binding {
    /// Canonical name, matching `KeyboardEvent.key` for the frontend picker.
    name: &'static str,
    /// Physical keys that trigger it.
    keys: &'static [Key],
}

/// Everything a player can realistically bind their scoreboard to. Kept to a
/// static table so lookups are allocation-free in the hook callback.
#[cfg(not(target_os = "android"))]
const BINDINGS: &[Binding] = &[
    Binding {
        name: "Tab",
        keys: &[Key::Tab],
    },
    Binding {
        name: "CapsLock",
        keys: &[Key::CapsLock],
    },
    Binding {
        name: "Space",
        keys: &[Key::Space],
    },
    Binding {
        name: "Escape",
        keys: &[Key::Escape],
    },
    Binding {
        name: "Backquote",
        keys: &[Key::BackQuote],
    },
    Binding {
        name: "Minus",
        keys: &[Key::Minus],
    },
    Binding {
        name: "Equal",
        keys: &[Key::Equal],
    },
    Binding {
        name: "BracketLeft",
        keys: &[Key::LeftBracket],
    },
    Binding {
        name: "BracketRight",
        keys: &[Key::RightBracket],
    },
    Binding {
        name: "Backslash",
        keys: &[Key::BackSlash, Key::IntlBackslash],
    },
    Binding {
        name: "Semicolon",
        keys: &[Key::SemiColon],
    },
    Binding {
        name: "Quote",
        keys: &[Key::Quote],
    },
    Binding {
        name: "Comma",
        keys: &[Key::Comma],
    },
    Binding {
        name: "Period",
        keys: &[Key::Dot],
    },
    Binding {
        name: "Slash",
        keys: &[Key::Slash],
    },
    Binding {
        name: "Enter",
        keys: &[Key::Return],
    },
    Binding {
        name: "Backspace",
        keys: &[Key::Backspace],
    },
    Binding {
        name: "Delete",
        keys: &[Key::Delete],
    },
    Binding {
        name: "Insert",
        keys: &[Key::Insert],
    },
    Binding {
        name: "Home",
        keys: &[Key::Home],
    },
    Binding {
        name: "End",
        keys: &[Key::End],
    },
    Binding {
        name: "PageUp",
        keys: &[Key::PageUp],
    },
    Binding {
        name: "PageDown",
        keys: &[Key::PageDown],
    },
    Binding {
        name: "ArrowLeft",
        keys: &[Key::LeftArrow],
    },
    Binding {
        name: "ArrowRight",
        keys: &[Key::RightArrow],
    },
    Binding {
        name: "ArrowUp",
        keys: &[Key::UpArrow],
    },
    Binding {
        name: "ArrowDown",
        keys: &[Key::DownArrow],
    },
    Binding {
        name: "Shift",
        keys: &[Key::ShiftLeft, Key::ShiftRight],
    },
    Binding {
        name: "Control",
        keys: &[Key::ControlLeft, Key::ControlRight],
    },
    Binding {
        name: "Alt",
        keys: &[Key::Alt, Key::AltGr],
    },
    Binding {
        name: "Meta",
        keys: &[Key::MetaLeft, Key::MetaRight],
    },
    Binding {
        name: "F1",
        keys: &[Key::F1],
    },
    Binding {
        name: "F2",
        keys: &[Key::F2],
    },
    Binding {
        name: "F3",
        keys: &[Key::F3],
    },
    Binding {
        name: "F4",
        keys: &[Key::F4],
    },
    Binding {
        name: "F5",
        keys: &[Key::F5],
    },
    Binding {
        name: "F6",
        keys: &[Key::F6],
    },
    Binding {
        name: "F7",
        keys: &[Key::F7],
    },
    Binding {
        name: "F8",
        keys: &[Key::F8],
    },
    Binding {
        name: "F9",
        keys: &[Key::F9],
    },
    Binding {
        name: "F10",
        keys: &[Key::F10],
    },
    Binding {
        name: "F11",
        keys: &[Key::F11],
    },
    Binding {
        name: "F12",
        keys: &[Key::F12],
    },
    Binding {
        name: "1",
        keys: &[Key::Num1],
    },
    Binding {
        name: "2",
        keys: &[Key::Num2],
    },
    Binding {
        name: "3",
        keys: &[Key::Num3],
    },
    Binding {
        name: "4",
        keys: &[Key::Num4],
    },
    Binding {
        name: "5",
        keys: &[Key::Num5],
    },
    Binding {
        name: "6",
        keys: &[Key::Num6],
    },
    Binding {
        name: "7",
        keys: &[Key::Num7],
    },
    Binding {
        name: "8",
        keys: &[Key::Num8],
    },
    Binding {
        name: "9",
        keys: &[Key::Num9],
    },
    Binding {
        name: "0",
        keys: &[Key::Num0],
    },
    Binding {
        name: "A",
        keys: &[Key::KeyA],
    },
    Binding {
        name: "B",
        keys: &[Key::KeyB],
    },
    Binding {
        name: "C",
        keys: &[Key::KeyC],
    },
    Binding {
        name: "D",
        keys: &[Key::KeyD],
    },
    Binding {
        name: "E",
        keys: &[Key::KeyE],
    },
    Binding {
        name: "F",
        keys: &[Key::KeyF],
    },
    Binding {
        name: "G",
        keys: &[Key::KeyG],
    },
    Binding {
        name: "H",
        keys: &[Key::KeyH],
    },
    Binding {
        name: "I",
        keys: &[Key::KeyI],
    },
    Binding {
        name: "J",
        keys: &[Key::KeyJ],
    },
    Binding {
        name: "K",
        keys: &[Key::KeyK],
    },
    Binding {
        name: "L",
        keys: &[Key::KeyL],
    },
    Binding {
        name: "M",
        keys: &[Key::KeyM],
    },
    Binding {
        name: "N",
        keys: &[Key::KeyN],
    },
    Binding {
        name: "O",
        keys: &[Key::KeyO],
    },
    Binding {
        name: "P",
        keys: &[Key::KeyP],
    },
    Binding {
        name: "Q",
        keys: &[Key::KeyQ],
    },
    Binding {
        name: "R",
        keys: &[Key::KeyR],
    },
    Binding {
        name: "S",
        keys: &[Key::KeyS],
    },
    Binding {
        name: "T",
        keys: &[Key::KeyT],
    },
    Binding {
        name: "U",
        keys: &[Key::KeyU],
    },
    Binding {
        name: "V",
        keys: &[Key::KeyV],
    },
    Binding {
        name: "W",
        keys: &[Key::KeyW],
    },
    Binding {
        name: "X",
        keys: &[Key::KeyX],
    },
    Binding {
        name: "Y",
        keys: &[Key::KeyY],
    },
    Binding {
        name: "Z",
        keys: &[Key::KeyZ],
    },
];

/// Index of `name` in [`BINDINGS`], case-insensitive.
#[cfg(not(target_os = "android"))]
pub fn binding_index(name: &str) -> Option<usize> {
    let name = name.trim();
    BINDINGS
        .iter()
        .position(|binding| binding.name.eq_ignore_ascii_case(name))
}

/// Canonical spelling of a key name, or `None` when it cannot be bound.
#[cfg(not(target_os = "android"))]
pub fn canonical(name: &str) -> Option<&'static str> {
    binding_index(name).map(|index| BINDINGS[index].name)
}

/// Android has no bindable keys: the overlay does not exist there.
#[cfg(target_os = "android")]
pub fn canonical(_name: &str) -> Option<&'static str> {
    None
}

/// Name to show for an index, used by the settings round trip.
#[cfg(not(target_os = "android"))]
pub fn name_of(index: usize) -> Option<&'static str> {
    BINDINGS.get(index).map(|binding| binding.name)
}

/// `true` when `key` is one of the physical keys bound to `index`.
#[cfg(not(target_os = "android"))]
pub fn matches(index: usize, key: Key) -> bool {
    BINDINGS
        .get(index)
        .is_some_and(|binding| binding.keys.contains(&key))
}

/// 1-based index of the configured key (`0` = unbound). Stored in an atomic so
/// the hook callback never takes a lock.
#[cfg(not(target_os = "android"))]
pub fn target(name: &str) -> u32 {
    binding_index(name).map_or(0, |index| index as u32 + 1)
}

/// Always unbound on Android (no hook, no overlay).
#[cfg(target_os = "android")]
pub fn target(_name: &str) -> u32 {
    0
}

/// Spawns the passive hook. It lives for the whole process and only reacts to
/// the configured key, so an idle game costs nothing.
#[cfg(not(target_os = "android"))]
pub fn start(shared: Arc<Shared>) {
    let spawned = std::thread::Builder::new()
        .name("valoradar-hotkey".to_string())
        .spawn(move || {
            let callback_shared = Arc::clone(&shared);
            let result = rdev::listen(move |event| {
                let (key, down) = match event.event_type {
                    EventType::KeyPress(key) => (key, true),
                    EventType::KeyRelease(key) => (key, false),
                    _ => return,
                };
                let target = callback_shared.hotkey_target.load(Ordering::Relaxed);
                if target == 0 || !matches(target as usize - 1, key) {
                    return;
                }
                callback_shared.on_hotkey(down);
            });
            if let Err(err) = result {
                eprintln!("valoradar: scoreboard key hook failed: {err:?}");
            }
        });
    if let Err(err) = spawned {
        eprintln!("valoradar: scoreboard key thread failed: {err}");
    }
}

/// No global keyboard hook on Android: rdev has no backend there, and a
/// passive low-level hook would require an accessibility service, which the
/// project rules out. The overlay does not exist on Android either.
#[cfg(target_os = "android")]
pub fn start(_shared: Arc<Shared>) {}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    #[test]
    fn tab_is_the_default_and_is_bound() {
        assert_eq!(canonical(DEFAULT_KEY), Some("Tab"));
        assert!(matches(
            binding_index("Tab").unwrap_or(usize::MAX),
            Key::Tab
        ));
    }

    #[test]
    fn names_are_case_insensitive_and_trimmed() {
        assert_eq!(canonical("  tab "), Some("Tab"));
        assert_eq!(canonical("q"), Some("Q"));
        assert_eq!(canonical("F10"), Some("F10"));
    }

    #[test]
    fn unknown_keys_cannot_be_bound() {
        assert_eq!(canonical("Hyper"), None);
        assert_eq!(canonical(""), None);
        assert_eq!(target("Hyper"), 0);
        assert_eq!(target(""), 0);
    }

    #[test]
    fn target_is_one_based_and_round_trips() {
        for name in ["Tab", "CapsLock", "Comma", "F7", "Z"] {
            let index = binding_index(name).expect("bound");
            assert_eq!(target(name) as usize, index + 1);
            assert_eq!(name_of(index), Some(name));
            assert!(matches(
                index,
                match name {
                    "Tab" => Key::Tab,
                    "CapsLock" => Key::CapsLock,
                    "Comma" => Key::Comma,
                    "F7" => Key::F7,
                    _ => Key::KeyZ,
                }
            ));
        }
    }

    #[test]
    fn modifier_names_accept_either_side() {
        let shift = binding_index("Shift").expect("bound");
        assert!(matches(shift, Key::ShiftLeft));
        assert!(matches(shift, Key::ShiftRight));
        let control = binding_index("Control").expect("bound");
        assert!(matches(control, Key::ControlRight));
        assert!(!matches(control, Key::Tab));
    }

    #[test]
    fn every_binding_has_a_name_and_a_key() {
        for (index, binding) in BINDINGS.iter().enumerate() {
            assert!(!binding.name.is_empty());
            assert!(!binding.keys.is_empty());
            assert_eq!(name_of(index), Some(binding.name));
        }
    }
}
