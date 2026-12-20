# AGENTS.md

Instructions for anyone (human or agent) changing this repository.

## Non-negotiable rules

1. **Passive HTTP only.** Never read or write game/client process memory, never
   inject code, never synthesise input, never auto-accept or auto-pick. The only
   allowed interaction with the outside world is the read-only HTTP/HTTPS calls
   defined in `src-tauri/src/endpoints.rs`.
2. **No `unsafe`, with exactly one exception.** `#![deny(unsafe_code)]` is set in
   `src-tauri/src/lib.rs` and `src-tauri/src/main.rs`. `src-tauri/src/focus.rs`
   opts out with a module-level `#![allow(unsafe_code)]` because the overlay gate
   needs three Win32 getters (`GetForegroundWindow`, `GetWindowTextW`,
   `GetClassNameW`) and the `EVENT_SYSTEM_FOREGROUND` hook; nothing else may use
   it, and no Win32 call may open a handle to the game process. No nightly
   features.
3. **No `.unwrap()` / `.expect()` outside tests.** `unwrap_used` and
   `expect_used` are denied by Cargo lints. Tests are exempt via
   `#![cfg_attr(test, allow(...))]`.
4. **All endpoints live in `src-tauri/src/endpoints.rs`.** A host name, port or
   API path anywhere else is a bug. The updater's `plugins.updater.pubkey` in
   `tauri.conf.json` is a signature verification key, not an endpoint; the
   manifest URL itself stays here (`UPDATE_MANIFEST`) and is injected at
   runtime.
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
   header block is defined. JSON and form-encoded posts alike: the RSO token
   exchange uses `Wire::post_form`.
8. **The lockfile has more than one home.** `endpoints::lockfile_paths()` lists
   every known location (ProgramData for older builds, Riot Client config for
   current ones) and the two field orders differ; never hardcode a single path or
   a single field order.
9. **Two auth sources, one credential store.** Credentials come from the local
   lockfile (desktop) or Riot Sign-On (`rso`, Android). `Shared::auth` is the
   single store both write into, keyed by source (`port:password` vs
   `rso:{puuid}`) — never add a second credential cache. RSO secrets
   (`rso.json`, `rso-session.json`) are write-only from the UI and are never
   serialized to the frontend.

## Commands

```bash
# Rust (run from src-tauri/)
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo fmt --check          # `cargo fmt` to fix
cargo test
cargo test -- --ignored live_   # opt-in: needs a running, signed-in client
cargo run --example storeprobe   # read-only Riot API drift probe (client running); prints status codes only, never tokens
cargo run --example historyprobe # same for match-history endIndex caps (10/20 answer, 30 -> HTTP 400)

# Frontend (run from the repository root)
pnpm install
pnpm build                 # tsc --noEmit && vite build
pnpm dev                   # vite dev server only

# App
pnpm tauri dev             # live mode, needs Valorant running
pnpm mock                  # dev + --mock (fake lockfile/session/roster/MMR)
VALORADAR_MOCK=1 pnpm tauri dev
pnpm tauri build           # release bundle (NSIS) in src-tauri/target/release
pnpm tauri android init    # once: generates src-tauri/gen/android (wipes manual edits!)
pnpm tauri android build --apk -t aarch64   # APK, one ABI; needs ANDROID_HOME + NDK_HOME
# Releases are versioned by release-please over Conventional Commits (see
# release-please-config.json): push conventional commits to main, merge the
# release PR CI opens, and the same workflow tags v<version>, publishes the
# release and attaches the signed NSIS installer + latest.json. The package is
# the repo root, so frontend-only commits release too; the version lives in
# VERSION and propagates to src-tauri/tauri.conf.json + src-tauri/Cargo.toml
# (annotated line) via extra-files. Cargo.lock refreshes on the next local
# cargo build — commit it with your next change.
# Local release builds need the signing key (createUpdaterArtifacts is on):
TAURI_SIGNING_PRIVATE_KEY=~/.tauri/valoradar.key pnpm tauri build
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
| Store | two requests per rotation (storefront POST + entitlements GET), cached on disk until Riot's own timer expires |
| Updates | one manifest probe per launch (desktop), never a timer |
| Android (RSO) | polls only while the app is foregrounded (`Shared::active`); no overlay webview exists; OAuth refresh grant instead of lockfile reads |
| Bundle | under 200 KB gzipped JS+CSS |
| Release binary + resources | well under 15 MB |

Rules that follow from it:

* Poll intervals live in `settings.rs`; never add a fixed `sleep` in the engine
  that ignores them.
* Never fetch the same player twice in one match. Everything goes through
  `cache::Cache` and `Shared::claim`.
* Never add a `setInterval`/`setTimeout` in the frontend for data refresh. A
  countdown that has to tick lives in its own component (`Store.tsx`) and skips
  its update while `document.hidden`.
* Do not add a UI dependency without checking the gzip delta in `pnpm build`.
* The overlay webview is created and destroyed by Rust
  (`Shared::apply_overlay`), never by CSS opacity in the frontend. It must not
  exist in the menu — it is not declared in `tauri.conf.json` on purpose.

## Android target (Riot Sign-On)

`src-tauri/gen/android` is a committed, generated Gradle project
(`pnpm tauri android init` created it; applicationId `app.valoradar.mobile`
from `tauri.android.conf.json`, minSdk 24, compileSdk 37). Build with
`pnpm tauri android build --apk -t aarch64`; needs `ANDROID_HOME` and
`NDK_HOME` (NDK 29). Re-running `tauri android init` regenerates the project
and **wipes the manifest's deep-link intent-filter** — the committed copy is
the reference.

* Android has no Riot Client: no lockfile, no `127.0.0.1` API, no overlay
  window, no global keyboard hook. `hotkey` and `overlay_window` compile to
  inert stubs under `cfg(target_os = "android")` (the `focus` non-Windows stub
  pattern); `rdev` is a `cfg(not(target_os = "android"))` dependency only.
  Never reintroduce a Windows-only API outside those stubs.
* Auth is Riot Sign-On (`rso.rs`): system browser + app deep link
  (`valoradar://rso-callback`, intent-filter in the committed manifest),
  authorization-code exchange at `auth.riotgames.com/token`, entitlements JWT
  at `entitlements.auth.riotgames.com`, own Riot ID from the official account
  API (`{cluster}.api.riotgames.com/riot/account/v1/accounts/me`). The region
  comes from the settings — the id token carries no region claim.
* The engine polls only while the app is foregrounded (`Shared::active`,
  reported by the frontend on `visibilitychange`); Android kills background
  work regardless.
* RSO needs a Riot-approved client (`client_id`, `client_secret`, exact
  `redirect_uri`), entered in Settings → Riot Sign-On (write-only). Without it
  every RSO entry point answers `not-configured`. `VALORADAR_AUTH=rso`
  exercises the whole flow on desktop.
* Calling the undocumented `pd`/`glz` endpoints with an RSO token is a
  deliberate, user-accepted risk — the same endpoints the desktop app already
  calls with local-client tokens. Every call stays read-only and cached.

## Design language: VALORANT Patch 13.06 client

Both windows imitate VALORANT's rebuilt 13.06 client; they do not have a visual
language of their own. When a reference exists, copy it instead of inventing an
alternative.

* **`design-tokens.css` at the repo root is the only source of colours, sizes and
  clips.** `src/styles.css` consumes the variables and
  `src-tauri/src/overlay_ui.rs` mirrors the geometry for window sizing; the
  `overlay_ui::tests::design_tokens_match` test parses the CSS and fails when the
  two drift. Update all three when a token changes.
* **Surfaces, sampled from the 13.06 client boards:** canvas `#0C1420`, panel
  `#101824`, header/nav bar `#081018`, ink `#F1EEE9`, muted `#6C7C80`, one accent
  `#FF4655`. The overlay is `rgba(16,24,36,0.92)`. No gradients, no blur, no
  glassmorphism, no shadows, no glow, no second hue.
* **One hairline weight**, `rgba(236,232,225,0.12)` for frames and section rules,
  `0.09` for row separators. The frame is always painted by an outer layer with the
  fill 1 px inside it, so the chamfer keeps its border.
* **One clipped corner** (top-left, 10 px, 45°) and no rounded corners anywhere
  except the rank badges. Buttons and cards reuse the same chamfer family.
* **Type:** Barlow Condensed (free stand-in for Tungsten/DIN Next). Condensed
  uppercase titles at 700 with `0.16em` tracking, 10 px letterspaced capitals for
  labels, 13-14 px body, tabular numerals right-aligned in fixed columns.
* **The panel never covers the kill feed.** `overlay_ui::place` clamps the top
  margin under `killfeed_reserve()`, which derives from the 480×336 box measured at
  1080p. Never bypass it, and keep the geometry tests for 1920×1080 and 2560×1440.
* **Fixed footprint:** width ≤ 320 px, height ≤ 40 % of the screen. Overflow
  condenses the layout (fewer columns), it never grows the panel. Column widths are
  fixed so values swap in place and the panel never shifts.
* **No animation except one 150 ms fade** on show and hide
  (`--vr-fade-ms`, `Shared::fade_out_overlay`). Nothing pulses, bounces or glows.
* **Hold to look.** The overlay is visible only while the scoreboard key is down
  (`Shared::overlay_visible`). The key is observed with a passive low-level hook
  in `hotkey` — never `RegisterHotKey`/`tauri-plugin-global-shortcut`, because that
  consumes the keystroke and would break the game's own scoreboard. Nothing may
  synthesize input; the hook callback must stay allocation-free.
* **Missing data renders a muted dash**, never an empty cell or a placeholder
  icon. The one exception: an incognito player has no Riot ID, so the agent name
  stands in for it (`PlayerView.incognito`, muted styling).
* **The audit trail lives in `docs/`:** `compare-1306.png` (client panel next to the
  overlay) and `overlay-in-client-1306.png` (composite, with the kill-feed reserve
  drawn). Regenerate them when the visual language changes.

## Conventions


* Rust modules are single-purpose: `lockfile`, `auth`, `state`, `roster`,
  `stats`, `cache`, `assets`, `gamedata`, `modes`, `players`, `profile`,
  `settings`, `shared`, `hotkey`, `mock`, `updater`, `commands`, `endpoints`,
  `http`, `wire`, `error`, `util`, `rso`, `overlay_window`.
* Agent, map and tier ids resolve **only** through `gamedata`; a queue id
  resolves **only** through `modes`. Never add a second lookup table, never
  render `unknown`/`0` while a mapping or a value is missing: the UI contract is
  a muted dash (`None` in Rust, `null` over IPC, `–` on screen).
* Prefer `&str`/`&Value` in parsers and return owned view structs; parsers are
  pure functions so they can be unit-tested with JSON fixtures inline.
* Every new parser needs a test with a realistic fixture plus at least one
  malformed-input case proving it returns `None`/`Err` instead of panicking.
* Frontend components that receive per-player data must be `memo`-wrapped and
  must not subscribe to the store themselves (only route roots subscribe).
* TypeScript strict mode is on; `tsc --noEmit` runs as part of `pnpm build`.
* Keep comments about *why*, not *what*.
* **Commits are Conventional Commits** (`feat:`, `fix:`, `perf:`, `refactor:`,
  `docs:`, `ci:`, `test:`, `chore:`, optional scope in parentheses).
  release-please derives the next version and `CHANGELOG.md` from them:
  `feat` bumps minor, `fix` patch, a `BREAKING CHANGE:` footer major. Never
  hand-edit version fields (`VERSION`, `tauri.conf.json`, `Cargo.toml`) or
  `CHANGELOG.md` — the release PR does it.

## Repository map

```
src/                  React + TypeScript (dashboard + overlay)
src/lib/store.ts      event stores, revision dedupe, hidden-window deferral
src/overlay/          the /overlay route (transparent window)
docs/                 design comparison screenshots used as the visual audit
design-tokens.css     overlay palette, geometry, type and placement tokens
src/dashboard/        profile, RR graph, match history, store, settings
src-tauri/src/        Rust backend (see module list above)
src-tauri/src/focus.rs     the only module allowed to use `unsafe`: Win32
                           foreground check + hook that hides the overlay on
                           alt-tab
src-tauri/src/store.rs     storefront parsing, entitlement/ownership and the
                           rotation-aware on-disk cache
src-tauri/src/updater.rs   signed in-app updates (desktop; store-managed stubs
                           on Android)
src-tauri/src/rso.rs     Riot Sign-On auth source (Android; opt-in on desktop)
src-tauri/src/overlay_window.rs
                       overlay webview management (desktop; inert stubs on Android)
src-tauri/gen/android/   generated Gradle project, committed: the manifest holds
                       the RSO deep-link intent-filter (init wipes it)
src-tauri/tauri.android.conf.json
                       Android identifier override (app.valoradar.mobile)
src-tauri/icons/      generated by scripts/gen-icons.mjs
scripts/              developer tooling (icon generation)
```
