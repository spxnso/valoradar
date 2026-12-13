# WORKLOG

A running record of decisions, references and deliberate omissions. Newest
chunks are appended at the bottom; each entry names the files it touched so a
chunk can be reverted on its own.

---

## 2026-12-13 · Chunk 1 — Hold-to-look overlay (scoreboard key)

**Goal.** The overlay must appear only while the player holds their scoreboard
key, exactly like the game's own scoreboard, and be completely hidden otherwise.

**Decision: passive low-level keyboard hook, not `tauri-plugin-global-shortcut`.**
The brief asked for the Tauri global-shortcut plugin. It cannot satisfy the
brief on Windows, for two independent reasons found by reading the code that
would actually run:

1. `tauri-plugin-global-shortcut` 2.4.1 delegates to `global-hotkey` 0.8.0,
   whose Windows backend calls `RegisterHotKey`
   (`global-hotkey-0.8.0/src/platform_impl/windows/mod.rs:96`). `RegisterHotKey`
   **consumes** the chord: the focused application never receives it. Registering
   `Tab` would therefore break VALORANT's own scoreboard — the exact behaviour we
   are imitating — and make Tab unusable system-wide.
2. That backend has no key-up path (no `WM_KEYUP` handling in the module), so
   "release to hide" cannot be expressed at all; the plugin would give a toggle,
   not a hold.

`rdev` 0.5.3 installs `WH_KEYBOARD_LL` and always returns `CallNextHookEx`
(`rdev-0.5.3/src/windows/listen.rs:41`), i.e. it observes without consuming, and
reports both press and release. That is the only way to honour "exactly like the
game's own scoreboard", "passive", "never send input" at once. The crate is the
only new dependency; `unsafe` stays forbidden crate-wide (it is `forbid`ed in
`Cargo.toml`), no game process is opened, nothing is synthesized, nothing polls.
Cost: the hook callback runs once per key/mouse event and returns immediately
for anything that is not the bound key.

**Key model.** `src-tauri/src/hotkey.rs` holds a static table of bindable keys
(`Tab` default, letters, digits, punctuation, F1–F12, modifiers, arrows) keyed
by the same names `KeyboardEvent.code` produces in the picker
(`src/lib/hotkey.ts`). Bindings are physical, so they survive non-US layouts.
The active binding is a `AtomicU32` index; a key event is one atomic load plus a
`contains` on a 1–2 element slice, allocation-free. An unknown name in
`settings.json` is repaired to `Tab` by `Settings::sanitized`, and the settings
picker validates by construction.

**Window lifecycle.** The webview is still created only when a game starts, but
now **hidden**: `Shared::apply_overlay` decides existence from
`overlay_window_wanted(enabled, phase)` and visibility from `overlay_visible(
hotkey_down, phase, enabled, roster_len)`. Outside agent select / match the
webview is destroyed (WebView2 is ~100 MB private); inside a game it stays
warm so the first Tab press is instant. A press shows the window then emits
`valoradar://overlay-visibility` with `true`; a release emits `false` and hides
the window after the 150 ms fade, cancelling the hide if the key came back.

**Focus.** The window keeps `focused(false)`, `skip_taskbar`, `always_on_top`,
`set_ignore_cursor_events(true)`; nothing calls `set_focus`, and the layer is
`pointer-events: none`.

**Verification (mock, 2026-12-13).**
`pnpm tauri dev -- --mock`, then a PowerShell harness that presses/releases the
key with `keybd_event` and reads `IsWindowVisible`/`GetForegroundWindow`:

```
overlay created, visible=False (expect False)
HELD    visible=True  fg_is_overlay=False
size 320x412
HOLD+1s visible=True
RELEASED visible=False fg_is_overlay=False
```

i.e. hidden before, visible for the whole hold, hidden 450 ms after release, and
the overlay never became the foreground window. The captured panel showed all 10
mock players with the incognito slot falling back to the agent name.

**Checks.** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test` (117 passed, 3 ignored live), `pnpm build` (79.2 KB JS + 3.6 KB CSS
gzipped).

**Files.** `src-tauri/src/hotkey.rs` (new), `src-tauri/src/lib.rs`,
`src-tauri/src/shared.rs`, `src-tauri/src/settings.rs`,
`src-tauri/src/commands.rs`, `src-tauri/Cargo.toml`, `src/lib/hotkey.ts` (new),
`src/lib/api.ts`, `src/lib/types.ts`, `src/overlay/Overlay.tsx`,
`src/dashboard/SettingsPanel.tsx`, `src/styles.css`, `README.md`, `AGENTS.md`.
