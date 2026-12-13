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

---

## 2026-12-13 · Chunk 2 — Product shell: onboarding, dashboard, tabs

**Goal.** tracker.gg-class product surface on top of the 13.06 client language:
first-run flow, a real profile page, a match list that answers questions, and
settings that all work.

**Window.** 1220×820 (was 1080×720), min 860×560. Below 1040 px the overview
stacks; below 940 px the two-column cards stack; below 820 px the match table
drops to four columns (result, map, K/D, RR). The dashboard is designed to be
read at 1180 px wide, which is what the default window gives after the frame.

**Onboarding (new, `src/dashboard/Onboarding.tsx`).** Three steps — region,
scoreboard key, overlay placement — each with a valid default, so Continue three
times is a complete setup. Choices persist through the same settings channel as
the dashboard; `Settings::onboarded` gates the flow, and Settings exposes
"Replay setup" so the flow is never a one-way door. Nothing requests a Riot
session during onboarding: the wizard works with the game closed.

**Overview.** Explicit grid placement instead of auto-flow: hero spans the page,
the RR chart owns the left column across two rows, trends and recent form stack
in the right rail. Every number is derived from data already in memory.

- Hero: 78 px rank badge, Riot ID, level · peak · wins this act, RR with the
  session delta, then K/D(5), HS%, win rate, matches. `Updated 1m ago` stamp.
- RR chart: hand-rolled SVG (`src/components/Sparkline.tsx`), 1.5 px
  non-scaling stroke, three hairline gridlines with interpolated RR labels, ink
  area at 10 %, dot on the last point. No chart library.
- Trend tiles: four tiles, each one fact (K/D last 5, HS% last 5, RR last 5,
  form) plus the five underlying values as cells. Replaced the first draft's
  proportional bars, which read as decoration and aligned to nothing.
- Recent form: five rows, outcome / agent / map / score / K/D / RR.

**Matches tab.** A five-cell summary strip (games, record, avg K/D, avg HS%,
RR net) over a two-column body: the full table (result, map, agent, score,
K/D/A, K/D, HS%, RR, 36 px rows) and a per-agent breakdown computed in one pass
over the same rows. Both are `memo`, both are pure functions of the profile.

**Settings.** Two explicit columns (a grid left a hole under the shorter card):
Account (region select + refresh + replay setup), Performance (three poll
intervals with hints, deep-stats switch), About (read-only disclaimer), Overlay
(enabled, keycap capture, click-through, margins + "dock under kill feed"),
System (mode, requests, cache, assets, key, version). Native selects,
checkboxes and number spinners are restyled — square, one accent — because they
were the only rounded/platform-looking controls left.

**Parity with the references.** Palette, 1 px hairlines, 10–12 px chamfers,
letterspaced capitals for labels against condensed caps for figures, tabular
numerals everywhere, one accent. No blur, no gradient, no shadow, no radius.

**Two bugs found and fixed while reviewing screenshots.**

1. *Settings save failed* (`io error 2`) in the console. `changeSettings` ran the
   save inside a `setState` updater; React invokes updaters twice under
   StrictMode, so two writes raced on the same `settings.json.tmp` and the second
   `rename` lost its source. The handler now keeps the latest value in a ref and
   saves exactly once (`Dashboard.tsx`), and `atomic_write` gives every write a
   unique temp name (`src-tauri/src/util.rs`, new test with 8 concurrent
   writers).
2. *Mock history was incoherent*: a loss could gain RR and every agent appeared
   once, which made the new per-agent card meaningless. The mock now derives
   `won` first, signs the RR delta from it, and draws agents from a four-agent
   pool (`src-tauri/src/mock.rs`).

**Also fixed.** `signedOutNote` matched the bare word "session", so any roster
error raised the "Riot session not available" banner; it now matches the error
kinds the engine actually emits. The diagnostics footer stopped repeating the
top bar (phase, mode) and now only reports cost plus failures.

**Checks.** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test` (118 passed, 3 ignored live), `pnpm build` (83.2 KB JS + 6.2 KB CSS
gzipped). Screens reviewed at 1236×859: onboarding 1–3, overview, matches,
settings, plus the hold-Tab overlay harness.
