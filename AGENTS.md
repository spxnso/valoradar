# AGENTS.md

Instructions for anyone (human or agent) changing this repository.

## Non-negotiable rules

1. **Passive HTTP only.** Never read or write game/client process memory, never
   inject code, never synthesise input, never auto-accept or auto-pick. The only
   allowed interaction with the outside world is the read-only HTTP/HTTPS calls
   defined in `src-tauri/src/endpoints.rs`.
2. **No `unsafe`.** `#![forbid(unsafe_code)]` is set in `src-tauri/src/lib.rs`.
   Do not remove it. No nightly features.
3. **No `.unwrap()` / `.expect()` outside tests.** `unwrap_used` and
   `expect_used` are denied by Cargo lints. Tests are exempt via
   `#![cfg_attr(test, allow(...))]`.
4. **All endpoints live in `src-tauri/src/endpoints.rs`.** A host name, port or
   API path anywhere else is a bug.
5. **Errors are typed.** Use `crate::error::{Error, Result}` (thiserror). A
   failed request or parse must degrade to `unknown` in the UI, never panic and
   never take the app down.
6. **The frontend never talks to Riot.** No URL, token or lockfile value reaches
   JavaScript; React only renders values produced by Rust.
7. **Remote Riot calls go through `wire`, never `reqwest`.** Riot matches
   `X-Riot-ClientPlatform` / `X-Riot-ClientVersion` case-sensitively and answers
   `400 INVALID_HEADERS` when those names arrive lowercased; `reqwest` lowercases
   every header name by design. `src-tauri/src/wire.rs` writes the request bytes
   itself and is the only place allowed to do so. `RiotAuth::new` is where the
   header block is defined.
8. **The lockfile has more than one home.** `endpoints::lockfile_paths()` lists
   every known location (ProgramData for older builds, Riot Client config for
   current ones) and the two field orders differ; never hardcode a single path or
   a single field order.

## Commands

```bash
# Rust (run from src-tauri/)
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo fmt --check          # `cargo fmt` to fix
cargo test
cargo test -- --ignored live_   # opt-in: needs a running, signed-in client

# Frontend (run from the repository root)
pnpm install
pnpm build                 # tsc --noEmit && vite build
pnpm dev                   # vite dev server only

# App
pnpm tauri dev             # live mode, needs Valorant running
pnpm mock                  # dev + --mock (fake lockfile/session/roster/MMR)
VALORADAR_MOCK=1 pnpm tauri dev
pnpm tauri build           # release bundle (NSIS) in src-tauri/target/release
```

`cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` and
`cargo test` must all pass before a change is considered done.

## Performance budget (hard requirements)

These are product requirements, not nice-to-haves: the app runs next to a
competitive game.

| Constraint | Value |
| --- | --- |
| Menu (idle) network | one lockfile read + at most two state probes per 10 s |
| Agent select | one pregame probe per 3 s, roster fetched once per match |
| Live match | one core-game probe per 10 s, no roster/stats refetch |
| Per-player stats | once per match (`Shared::claim` + generation counter), then disk cache with TTL |
| Frontend timers | none — events only |
| Hidden windows | no React work (`document.hidden` defers notifications) |
| Roster re-renders | memoised rows; unchanged players keep object identity |
| Bundle | under 200 KB gzipped JS+CSS |
| Release binary + resources | well under 15 MB |

Rules that follow from it:

* Poll intervals live in `settings.rs`; never add a fixed `sleep` in the engine
  that ignores them.
* Never fetch the same player twice in one match. Everything goes through
  `cache::Cache` and `Shared::claim`.
* Never add a `setInterval`/`setTimeout` in the frontend for data refresh.
* Do not add a UI dependency without checking the gzip delta in `pnpm build`.
* The overlay webview is created and destroyed by Rust
  (`Shared::apply_overlay`), never by CSS opacity in the frontend. It must not
  exist in the menu — it is not declared in `tauri.conf.json` on purpose.

## Overlay design rules

The overlay must look like an extension of VALORANT's own HUD, not like an app on
top of it.

* **`design-tokens.css` at the repo root is the only source of overlay colours,
  sizes and clips.** `src/styles.css` consumes the variables and
  `src-tauri/src/overlay_ui.rs` mirrors the geometry for window sizing; the
  `overlay_ui::tests::design_tokens_match` test parses the CSS and fails when the
  two drift. Update all three when a token changes.
* **Brand values are non-negotiable:** background `rgba(15,25,35,0.85)`, border
  `rgba(236,232,225,0.12)`, text `#ECE8E1`, muted `#5A6672`, and exactly one
  accent, `#FF4655`. No gradients, no blur, no glassmorphism, no shadows, no glow.
* **One clipped corner** (top-left, 8 px, 45°) and no rounded corners anywhere
  except the rank badges.
* **The panel never covers the kill feed.** `overlay_ui::place` clamps the top
  margin under `killfeed_reserve()`, which derives from the 480×336 box measured at
  1080p. Never bypass it, and keep the geometry tests for 1920×1080 and 2560×1440.
* **Fixed footprint:** width ≤ 320 px, height ≤ 40 % of the screen. Overflow
  condenses the layout (fewer columns), it never grows the panel. Column widths are
  fixed so values swap in place and the panel never shifts.
* **No animation except one 150 ms fade** on show and hide
  (`--vr-fade-ms`, `Shared::fade_out_overlay`). Nothing pulses, bounces or glows.
* **Missing data renders a muted dash**, never an empty cell or a placeholder
  icon.

## Conventions


* Rust modules are single-purpose: `lockfile`, `auth`, `state`, `roster`,
  `stats`, `cache`, `assets`, `profile`, `settings`, `shared`, `mock`,
  `commands`, `endpoints`, `http`, `wire`, `error`, `util`.
* Prefer `&str`/`&Value` in parsers and return owned view structs; parsers are
  pure functions so they can be unit-tested with JSON fixtures inline.
* Every new parser needs a test with a realistic fixture plus at least one
  malformed-input case proving it returns `None`/`Err` instead of panicking.
* Frontend components that receive per-player data must be `memo`-wrapped and
  must not subscribe to the store themselves (only route roots subscribe).
* TypeScript strict mode is on; `tsc --noEmit` runs as part of `pnpm build`.
* Keep comments about *why*, not *what*.

## Repository map

```
src/                  React + TypeScript (dashboard + overlay)
src/lib/store.ts      event stores, revision dedupe, hidden-window deferral
src/overlay/          the /overlay route (transparent window)
design-tokens.css     overlay palette, geometry, type and placement tokens
src/dashboard/        profile, RR graph, match history, settings
src-tauri/src/        Rust backend (see module list above)
src-tauri/icons/      generated by scripts/gen-icons.mjs
scripts/              developer tooling (icon generation)
```
