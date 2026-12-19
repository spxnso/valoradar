# Valoradar

A lightweight, **read-only** Valorant lobby tracker for Windows. During agent
select and live matches it shows every player's rank, RR, level and recent form
in a click-through overlay, and it keeps your own rank, RR curve and match
history in a normal desktop window.

An **Android companion build** signs in with Riot's SSO instead of the PC client
lockfile and shows the same dashboard — live agent select and match state while
the app is open — without the in-game overlay (see
[Android companion build](#android-companion-build)).

Built with Tauri v2: Rust backend, React + TypeScript frontend.

> **Unofficial and not affiliated with Riot Games.** Valoradar is not endorsed
> by or associated with Riot Games, and does not reflect the views or opinions
> of Riot Games or anyone officially involved in producing or managing Riot
> Games products. VALORANT and Riot Games are trademarks or registered
> trademarks of Riot Games, Inc. VALORANT © Riot Games, Inc. All rights reserved.

## Why it exists

Existing trackers are Electron/Tauri apps that poll hard, fetch every player on
every event and keep WebView processes warm in the background. Valoradar is built
around one requirement: **it runs next to a competitive game**, so idle cost has
to be near zero.

## Features

* **Hold-to-look overlay** (default Tab, rebindable): all 10 players appear while
  the scoreboard key is held and vanish when it is released, exactly like the
  game's own scoreboard. The key only works while VALORANT owns the foreground
  (Win32 `GetForegroundWindow`, title + window class), and the panel disappears the
  instant the game loses focus — alt-tabbing never leaves it floating over the
  desktop. Agent portrait, Riot ID with the rank badge beside it, then the
  mode's fixed columns: ranked queues show RR · K/D · HS · PEAK (the peak rank
  badge), casual queues swap RR for the account level, score modes lead with
  kills. Allies above, enemies below. An incognito opponent has no Riot ID, so
  the agent they locked is shown instead.
* Dashboard with your own profile: a player-card hero, current and peak rank
  badges, RR, season wins, K/D, headshot rate, an RR graph, most played agents,
  maps and weapons, recent form and match history.
* **Match pages**: both teams, every player with agent portrait, rank at the time,
  level, K/D/A, K/D, HS%, ACS and damage, plus per-team totals. Any row opens that
  player's profile.
* **Player profiles** for anyone: from the live roster, a match page or the search
  bar. Same hero, rating badges, roll-ups and history, with a muted dash wherever
  the source has no value.
* **Global search by Riot ID** through the community HenrikDev API: type
  `name#tag`, pick the region, open the profile. The key is free and user-supplied
  (Settings → Global search); without one, search still filters the players you
  have already met. Responses are cached, `429` backs off, and any failure shows a
  readable state instead of an empty page.
* **Store page**: the four daily offers, the featured bundle with its timer and
  the Night Market when Riot is running one, each with skin art, VP price, a
  discount marker and an "Owned" state resolved from your entitlements. The
  storefront is cached until Riot's own rotation timer runs out, so reopening the
  page inside a rotation costs zero requests; with the client closed the page says
  so instead of showing an empty shell.
* **Signed auto-updates** (Windows): one manifest check per launch; when a newer
  signed build exists, a banner offers to download and stage it — passive
  install, applied on the next restart, never mid-game. Settings → Updates has
  the manual check, release notes and download progress. Android builds update
  through their store.
* Region selection (EU / NA / AP / KR / BR / LATAM / PBE), overlay on/off,
  scoreboard key, click-through on/off, screen corner, poll intervals.
* Persistent per-PUUID cache: meeting the same player again costs zero requests.
* `--mock` mode: the whole UI works with fake lockfile/session/roster/MMR data,
  no Valorant client needed.
* Degrades gracefully: any failed request or parse shows `Unknown` for that
  player instead of breaking the overlay.

## Safety

Valoradar is passive:

* it **only** performs read-only HTTP requests against the local client API and
  the public Riot player-data endpoints;
* it never reads or writes game process memory, never injects code, never sends
  input to the game;
* it has no auto-accept, auto-pick or any other gameplay automation;
* `unsafe` is denied crate-wide (`#![deny(unsafe_code)]`) with one documented
  exception: `src-tauri/src/focus.rs` reads the foreground window title and class
  through three Win32 getters and installs a `EVENT_SYSTEM_FOREGROUND` hook. It
  opens no handle to the game, reads no memory and writes nothing.

Everything it does is what the game client already exposes to any local process
that can read the lockfile.

## Requirements

* Windows 10/11 (x64) with the WebView2 runtime (preinstalled on Windows 11; the
  installer bootstraps it on Windows 10).
* [Rust](https://rustup.rs) stable (MSVC toolchain) and Node.js 20+ with pnpm for
  building from source.
* Valorant running for live data. Not required in mock mode.

## Quick start

```bash
pnpm install

pnpm tauri dev          # live, needs the Valorant client
pnpm mock               # mock mode: fake data, no Valorant needed
```

`pnpm mock` is `tauri dev -- -- --mock` (the first `--` separates Tauri CLI args
from runner args, the second passes `--mock` to the app). The app also honours
`VALORADAR_MOCK=1`.

Three optional variables make mock runs reproducible for screenshots and QA:

```bash
VALORADAR_MOCK_QUEUE=deathmatch pnpm mock   # cycle one queue instead of the three
VALORADAR_MOCK_HOLD=1           pnpm mock   # skip the menu pause, start in a lobby
```

Neither affects a live session: `--mock` prints `mock` in the diagnostics bar and
in the snapshot. There is deliberately **no** way to force the overlay open: it
is bound to the scoreboard key and nothing else.

Release build:

```bash
pnpm tauri build
# -> src-tauri/target/release/valoradar.exe
# -> src-tauri/target/release/bundle/nsis/Valoradar_0.1.0_x64-setup.exe
```

Build through the Tauri CLI, not `cargo build --release` directly: the CLI adds
Tauri's `custom-protocol` feature, without which the binary loads the dev server
URL instead of the bundled frontend.

## Android companion build

The same repo builds an Android app (`app.valoradar.mobile`) that complements
the PC client rather than replacing it: VALORANT still runs on the PC, the
phone shows the dashboard — own profile, rank/RR, match history, store, and
the live agent-select/match roster while the app is in the foreground.

Differences from the Windows build, by platform reality:

* **Sign-in is Riot Sign-On (RSO)**, not the lockfile: the app opens Riot's
  login page in the system browser and picks up the redirect through the
  `valoradar://rso-callback` deep link. The authorization code is exchanged
  in Rust; tokens never reach the frontend.
* **No overlay, no scoreboard-key hook.** Android has no overlay window over
  another app and no passive global keyboard hook; the live roster renders in
  the dashboard's *Current match* tab instead.
* **Polling runs only while the app is foregrounded** — Android kills
  background work anyway.
* Region comes from Settings (the RSO id token carries no region claim).

### Prerequisites

* Android SDK (platform 37 + build-tools) and **NDK 29**, Java 17+;
  `ANDROID_HOME` and `NDK_HOME` set.
* Rust targets: `rustup target add aarch64-linux-android` (the CLI installs
  the rest on `android init`).

### Build

```bash
pnpm tauri android init                     # once; regenerates gen/android
pnpm tauri android build --apk -t aarch64   # APK for one ABI
# -> src-tauri/gen/android/app/build/outputs/apk/...
```

`src-tauri/gen/android` is **committed on purpose**: its manifest carries the
deep-link intent-filter, and re-running `android init` wipes manual edits.

### Riot Sign-On setup (required before first sign-in)

1. Apply for an RSO client in the Riot Developer Portal (approval can take
   days to weeks). Register the redirect URI `valoradar://rso-callback`
   exactly — Riot compares it character for character.
2. In the app: **Settings → Riot Sign-On**, paste the client ID, client secret
   and redirect URI. The secret is write-only (stored in `rso.json`, never
   returned to the UI), same pattern as the HenrikDev key.
3. **Sign in with Riot** on the dashboard. The session persists in
   `rso-session.json` (refresh token) and renews itself.

Without a registered client every RSO entry point answers `not-configured`
and the dashboard shows the setup form instead. `VALORADAR_AUTH=rso` exercises
the whole flow on the desktop build for development.

> **Risk note.** Like the Windows build, the Android app reads Riot's
> undocumented `pd`/`glz` endpoints — with an RSO token instead of a
> local-client token. Riot's third-party terms do not sanction this; the calls
> are read-only and cached, but endpoints can change without notice.

## How it works

```
Valorant client
  %ProgramData%\Riot Games\Metadata\valorant.lockfile      (older builds)
  %LOCALAPPDATA%\Riot Games\Riot Client\Config\lockfile    (current builds)
        │   both are scanned, first hit wins: name:port:password:protocol:pid
        │   (the client file is name:pid:port:password:protocol) — re-read every
        │   cycle, since the port changes on every client restart
        ▼
  https://127.0.0.1:{port}      /chat/v1/session, /entitlements/v1/token
        │                        (Basic auth riot:<password>, self-signed cert)
        ▼
  https://glz-{region}-1.{shard}.a.pvp.net
        │   /pregame/v1/players/{puuid}   -> agent select match id
        │   /core-game/v1/players/{puuid} -> live match id
        │   /pregame/v1/matches/{id}      -> 10 players (no names)
        │   /core-game/v1/matches/{id}    -> 10 players
        │   /match-details/v1/matches/{id}
        ▼
  https://pd.{shard}.a.pvp.net
        │   /name-service/v2/players      -> Riot IDs for the lobby (one POST)
        │   /mmr/v1/players/{puuid}       -> tier, RR, level, peak
        │   /mmr/v1/players/{puuid}/competitiveupdates?size=20 -> RR graph
        │   /match-history/v1/history/{puuid}?startIndex=0&endIndex=5 -> match ids
        ▼
  https://valorant-api.com  (no key)  version, agents, tiers, maps  (cached 24h)
```

Rust turns all of that into one `Snapshot` value and emits it to both windows
(`valoradar://snapshot`). React never sees a token or a URL. The overlay webview
is created by Rust only while the phase is `agent_select` or `in_match`, and
destroyed when the phase changes back.

### Modules (`src-tauri/src`)

| Module | Responsibility |
| --- | --- |
| `endpoints` | every host, base URL and path; region/shard table; lockfile candidates |
| `lockfile` | locate (both client layouts), parse (JSON and colon formats), poll |
| `auth` | local session + tokens, expiry handling, 401 recovery; the shared credential store both auth sources write into |
| `rso` | Riot Sign-On: authorize URL, code/refresh exchange, entitlements, account identity, session persistence (Android) |
| `overlay_window` | overlay webview management (desktop; inert stubs on Android) |
| `http` | pooled local/assets clients, `RiotAuth` header block, scoped TLS bypass |
| `wire` | exact-case HTTP/1.1 over TLS for the Riot APIs (see below) |
| `state` | the adaptive polling engine (offline / menu / agent select / match) |
| `roster` | pregame + core-game parsing, ally/enemy split, name resolution |
| `stats` | MMR, RR history, match history and match-detail parsing |
| `cache` | per-PUUID TTL cache, atomically persisted JSON |
| `assets` | valorant-api agents/tiers/maps, disk cache, offline fallbacks |
| `gamedata` | the one place an agent, map or tier id becomes a name/icon |
| `modes` | queue registry: display name, ranked flag, which stat columns apply |
| `matches` | stored match records: scoreboard view, per-match aggregates, incremental history |
| `players` | any player's profile: fetch, roll-ups, Riot ID search |
| `henrik` | community stats provider behind a trait: key, reply cache, retry/backoff |
| `profile` | own profile, RR curve, match history |
| `store` | storefront offers, featured bundle, Night Market, ownership, rotation cache |
| `focus` | Win32 foreground gate: the overlay only exists over the game window |
| `settings` | persisted user settings |
| `shared` | snapshot/profile state, overlay visibility, diagnostics |
| `mock` | deterministic fake data for `--mock` |
| `updater` | signed in-app updates from GitHub Releases (desktop; store-managed stubs on mobile) |
| `commands` | the small IPC surface exposed to React |

### Why `wire` writes the request bytes

Riot's gateway matches the `X-Riot-ClientPlatform` and `X-Riot-ClientVersion`
header names **case-sensitively**: the same request with those names lowercased
comes back `400 {"errorCode":"INVALID_HEADERS"}`, which is reproducible with
`curl -H "x-riot-client-platform: ..."`. Every general-purpose Rust HTTP client
lowercases header names by design, because HTTP/2 requires it, so `wire` writes
the request bytes itself over `tokio-rustls`, in Riot's exact casing, and pools
one keep-alive connection per host. `rustls`, `tokio-rustls` and `webpki-roots`
were already in the tree behind `reqwest`'s rustls backend, so this adds no
compiled code and no measurable startup cost.

## Performance and resource budget

Design rules (enforced in review, see `AGENTS.md`):

* **Idle (menu):** one lockfile file read and at most two tiny state probes per
  10 s. No roster, no stats, no asset polling.
* **Agent select:** one pregame probe per 3 s. Roster fetched once; each unknown
  player is resolved once, then cached.
* **Live match:** one core-game probe per 10 s, state only. Once the roster and
  all players are cached, nothing else is fetched for the rest of the match.
* **Never twice per match:** a generation counter plus a claimed-PUUID set make
  refetching the same data in one match impossible.
* **Persistent cache:** `%APPDATA%\app.valoradar.desktop\players.json` (rank 2 h
  TTL, recent form 6 h TTL, unused entries pruned after 14 days).
* **Frontend:** no timers, no polling, `memo` everywhere, unchanged players keep
  object identity, hidden windows defer every notification.
* **Overlay window:** does not exist in the menu at all. The webview is built
  hidden when agent select starts, shown only while the scoreboard key is held and
  **destroyed** when the phase leaves the match, so an idle Valoradar runs a single
  WebView2 and a panel that is not being looked at costs nothing.
* **Passive key observation:** `hotkey` installs one `WH_KEYBOARD_LL` hook that
  returns `CallNextHookEx`, so VALORANT still receives every keystroke — the game's
  own scoreboard keeps working and nothing is ever synthesized.
* **Foreground gate:** one `GetForegroundWindow` per key press (two stack buffers,
  no allocation) plus a `EVENT_SYSTEM_FOREGROUND` hook that fires only when the
  foreground window changes. Nothing polls, and no handle to the game is opened.
* **Store:** two requests per rotation (the storefront `POST` and the
  entitlements `GET`; offer costs ride inline in the v3 payload), then served from
  `%APPDATA%\app.valoradar.desktop\store.json` until Riot's
  `SingleItemOffersRemainingDurationInSeconds` expires. The countdown is one
  memoised component that pauses while the window is hidden.
* **Current match tab:** rendered only while the phase is agent select or in a
  match, so a finished game can never leave a stale scoreboard on screen.
* **Two HTTP clients for the whole process**, keep-alive reuse, TLS verification
  disabled only for `127.0.0.1`.
* **Updates:** one manifest probe per launch on desktop, never a timer; the
  download only runs when the player clicks Install, and passive mode applies it
  on the next restart.

Budget: JS+CSS bundle under 200 KB gzipped, release binary + resources well under
15 MB. Actual values: **95.4 KB JS + 9.5 KB CSS gzipped** (React + app code, and
six self-hosted Barlow / Barlow Condensed woff2 subsets — no webfont CDN), a
**5.1 MB** `valoradar.exe` and a **2.17 MB** NSIS installer, plus the numbers in
the table below.

### Measured footprint

Measured on Windows 11 (23H2), release build from `pnpm tauri build`, WebView2
runtime, 2560×1440, `--mock` for the gameplay rows and a normal run with VALORANT
closed for the idle row. The sampler (PowerShell) walks `valoradar.exe` plus its
own `msedgewebview2.exe` children every 500 ms and reports the sum of working set
and private memory and the CPU delta over 120 s, as a percentage of **one core**.
Working set counts WebView2's shared DLL pages once per process, which is why the
private figure is listed next to it. Measurement noise is ±0.2 MB / ±0.05 %.

| State | Processes | Working set | Private | CPU (one core) | Network |
| --- | --- | --- | --- | --- | --- |
| Idle, VALORANT closed (offline) | 7 | 362 MB | 156 MB | 0.0 % | 0 TCP sockets, 0 requests |
| In menu, overlay webview torn down | 7 | 391 MB | 206 MB | 0.0 % | 1 state probe / 10 s |
| Agent select / in match, overlay shown | 8 | 467 MB | 198 MB | 0.10 % | roster + stats once per match |
| Agent select, mock driver pushing 2 updates/s | 8 | 465 MB | 211 MB | 1.9 % | – |

Notes:

* The 0.0 % rows are literally below the sampler's resolution: no 500 ms sample
  moved the process-tree CPU time by a reportable amount. A 60 s per-process
  sample of `valoradar.exe` in the idle row reports 0 ms of CPU time.
* "Overlay shown" means the scoreboard key is held. Between presses the window is
  hidden, so the 467 MB row is the cost of *looking*, not of the match; the
  in-match plateau with the panel hidden is the 0.0 % row plus one state probe
  every 10 s.
* The last row is a synthetic worst case: `--mock` re-emits the roster twice a
  second during agent select, while the real engine emits only when content
  changes. The 0.10 % row is the in-match plateau with the overlay rendered and
  nothing being fetched or animated.
* Almost all of the footprint is WebView2 itself (browser, GPU, network and
  renderer processes); the Rust process alone sits at 28 MB of working set. The
  overlay webview adds ~75 MB of working set and one process, and only while a
  game is on.
* Startup costs about 4 s of CPU once (WebView2 cold start + first render) — the
  numbers above are steady state.

## Design language: the Patch 13.06 client

Both windows imitate VALORANT's rebuilt 13.06 client rather than carrying a visual
language of their own. Every colour, size and clip is defined once in
[`design-tokens.css`](design-tokens.css); `src/styles.css` consumes it and
`src-tauri/src/overlay_ui.rs` mirrors the geometry so the window is sized and placed
before React renders. A test parses the tokens file and fails if the two drift
apart.

The values were sampled from the Riot designers' board for the patch (two 1920 px
lobby frames) — see the reference list in `design-tokens.css`:

| Token | Value | Where it was measured |
| --- | --- | --- |
| canvas | `#0C1420` | dominant colour of the home background |
| panel | `#101824` | party panel fill, ~8 % above the canvas |
| header bar | `#081018` | top nav strip, darker than the canvas |
| hairline | `rgba(236,232,225,0.12)` | panel frames and section rules, `#2A3138` on a panel |
| ink | `#F1EEE9` | titles and values |
| muted | `#6C7C80` | labels, units, dashes — cooler than the brand slate |
| accent | `#FF4655` | active tab, enemies' header, own-row highlight, nothing else |

* **Geometry** — 45° chamfer on the top-left, 10 px, via `clip-path`. No radius
  anywhere except the rank badge art. The frame is painted by an outer layer with
  the fill 1 px inside it, so the chamfer keeps its hairline; cards do the same.
* **Type** — Barlow Condensed (free stand-in for Tungsten/DIN Next): 700 condensed
  caps for titles with `0.16em` tracking, 10 px letterspaced capitals for labels,
  13-14 px body, tabular numerals so columns never wobble.
* **Density** — 30 px rows for the overlay (the HUD's own row height), 1 px
  separators, one fact per cell, fixed column widths so values swap in place.
* **Placement** — one panel, top-right, 16 px from the screen edge, at most 320 px
  wide and 40 % of the screen height. It docks **below VALORANT's kill feed**: the
  top margin is clamped to leave the measured kill-feed box (480×336 at 1080p,
  scaled by screen height) clear, so a saved position can never cover it. Content
  that exceeds the height budget condenses (fewer columns) instead of growing.
* **Motion** — a single 150 ms fade on show and hide. Nothing pulses or glows.
* **Behaviour** — hold the scoreboard key to look, release to hide; the window is
  invisible (and not composited) the rest of the time. The key is rebindable in
  Settings; the hook only observes it, it never consumes it.
* **Missing data** — a muted dash. The one substitution: an incognito opponent has
  no Riot ID, so their **agent name** stands in for it, rendered muted.
* **Proof** — [`docs/compare-1306.png`](docs/compare-1306.png) puts the client's
  party panel next to the overlay, and
  [`docs/overlay-in-client-1306.png`](docs/overlay-in-client-1306.png) composites the
  overlay over a 13.06 client frame with the kill-feed reserve drawn.

Drag the panel by its title bar (turn off *Click-through overlay* in Settings
first), or set the top/right margins numerically; the position persists in
`settings.json` and is clamped again on the next launch. The overlay is hidden (the
webview is destroyed, not just hidden) whenever the phase is `menu` or `offline`.

### Dashboard

The main window reuses the same system: `#081018` chrome, tabs as tracked capitals
with a red rule under the active one, panels with the same chamfer and hairline,
lobby-style list rows and a white-on-black primary action (the client reserves red
for state, not for buttons).

The profile hero paints the player card's wide art as a flat, dimmed backdrop
(`opacity .34`, no gradient, no blur) so the card art never fights the type; the
small art fills the 64 px avatar plate, which falls back to the player's initial
and a red tick when no card is known. Two rating cells sit behind a hairline:
current tier + RR with the last delta, and the peak tier reached.

Tables keep one fact per column with fixed tracks, so a value arriving never
shifts a neighbour. Columns that a source cannot fill are dropped rather than
dashed: a community profile has no per-match RR, so the RR column disappears and
the rating card becomes one line of copy instead of an empty chart.

### Player pages and global search

Clicking a row in the live roster, a match scoreboard or a search result opens the
same player page; the layout is the one described above. The Riot pipeline answers
when the player is local (full history, RR curve, per-match deltas), and the
community provider answers for everyone else with its own `source` flag, which the
UI uses to decide what to show.

Global search is region-scoped on purpose: Riot IDs are not unique across regions,
so the search bar carries a region selector and the profile page can switch region
when an account is not found. The key is stored in `henrik.json` under the app data
folder, is never returned to the UI, and is only sent to `api.henrikdev.xyz`.


### Store

![Daily offers and the featured bundle](docs/store-regular.png)

![Night Market](docs/store-night-market.png)

## Borderless-windowed note

The overlay is an always-on-top, frameless, transparent, click-through window
(`set_ignore_cursor_events(true)`). For it to render **above** the game it must be
in **borderless windowed** mode (or windowed); exclusive fullscreen bypasses the
Windows composition path that overlays need, so the overlay will not be visible
there. Set *Settings → Video → Display Mode → Borderless* in VALORANT.

The overlay sits 16 px from the top-right of the primary monitor by default and
never steals focus or the mouse.

## Configuration

* Settings: `%APPDATA%\app.valoradar.desktop\settings.json` (also editable in the
  app).
* Player cache: `%APPDATA%\app.valoradar.desktop\players.json`.
* Static assets: `%APPDATA%\app.valoradar.desktop\assets.json` (24 h TTL).
* Flags: `--mock` (fake data) — or `VALORADAR_MOCK=1`;
  `VALORADAR_AUTH=rso|lockfile` overrides the credential source (desktop
  testing of the RSO flow).
* RSO client config: `rso.json` (write-only via Settings) and session:
  `rso-session.json`, both in the app data folder (app-private sandbox on
  Android).

## Troubleshooting

| Symptom | Cause / fix |
| --- | --- |
| "waiting for the Valorant client" | No lockfile in any known location. Start VALORANT (the client, not just the launcher); the dashboard's status line names the reason. |
| Dashboard stuck on "Not signed in" | The client is running but `/chat/v1/session` failed. The status line next to the phase chip shows the exact step that failed (`lockfile-missing`, `lockfile-malformed`, `status`, `timeout`). |
| Ranks stay `Unknown` | Wrong region, or the Riot endpoints rejected the cached client version. Change the region in Settings, then Refresh. A `400` here means a header-casing regression in `wire`. |
| Overlay invisible in game | The game is in exclusive fullscreen. Switch to borderless windowed. |
| Overlay is clickable / blocks aim | Enable *Click-through overlay* in Settings. |
| `401` in the log | Cached tokens expired; they are refreshed automatically on the next cycle. |
| Assets never load | valorant-api.com unreachable; rank names fall back to a built-in table and badge images are omitted. |

## Verification status

Verified on Windows 11 with the release build, with `pnpm mock`, and against a
running, signed-in VALORANT client:

* live client: the lockfile is found in `%LOCALAPPDATA%\Riot Games\Riot Client\Config\lockfile`,
  `/chat/v1/session` + `/entitlements/v1/token` sign in, the release version is
  fetched from valorant-api.com, `pd /mmr/v1/players/{puuid}` returns a tier
  ladder and the `glz /core-game/v1/players/{puuid}` probe answers as documented.
  All three are opt-in tests: `cargo test -- --ignored live_`;
* the mock cycle drives menu → agent select → in match, the overlay webview is
  created on agent select, docks under the kill feed and is destroyed again in
  the menu (7 processes / 391 MB, versus 8 / 467 MB while it is shown);
* the overlay renders all 10 players with agent icons, rank badges, RR, level,
  K/D(5) and win rate, allies above and enemies below, in a single 320 px panel
  that stays clear of the kill feed at 1920×1080 and 2560×1440 (the geometry is
  asserted in `overlay_ui` tests, not just eyeballed);
* the dashboard renders the profile card, RR curve, match history, settings, the
  engine status line and the diagnostics footer;
* hold-to-show: with the binding set to `A`, a synthetic key press produced
  `KeyPress(KeyA)` in the hook, the panel appeared over the desktop while the key
  was down (`rect 2224,460 320x412`) and disappeared on release, with the phase
  untouched. The binding name is a `KeyboardEvent.key` value (`Tab`, `A`,
  `Escape`), and an unknown name is repaired to `Tab`;
* `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`
  (118 tests, 3 of them opt-in live checks) and `pnpm build` pass.

Not verified: the roster/stats fan-out against a full 10-player lobby in a real
agent select (the individual requests are verified live; the mock covers the rest of the path), the overlay over an exclusive-fullscreen game, and the default
`Tab` binding by synthetic input — `VK_TAB` injected with `keybd_event`/`SendInput`
is filtered before it reaches any `WH_KEYBOARD_LL` hook in this environment (a
bare C# hook probe sees it no more than the app does), so the end-to-end hold was
verified with `A` instead. Hardware keystrokes are unaffected; the hook only
reads them.

### Android verification (2026-12-18)

* `cargo check --target aarch64-linux-android` passes with NDK 29 (whole
  crate: tauri, both plugins, rustls/ring) and the release `.so` links;
  `pnpm tauri android build --apk -t aarch64` assembles
  `app-universal-release-unsigned.apk` (8.9 MB, unsigned pending a release
  keystore).
* Host suite stays green: `cargo clippy --all-targets -- -D warnings`,
  `cargo fmt --check`, `cargo test` (200 passed), `pnpm build`
  (94.31 kB JS + 9.45 kB CSS gzipped).
* Not verified: the RSO flow against Riot's real servers (no approved client
  yet), on-device runtime behaviour, and the deep link on a physical device
  or emulator.

## Releasing

Versions, the changelog and releases are managed by
[release-please](https://github.com/googleapis/release-please) over
[Conventional Commits](https://www.conventionalcommits.org/):

1. Land changes on `main` as conventional commits (`feat: …`, `fix: …`).
   `feat` bumps the minor version, `fix` the patch, a `BREAKING CHANGE:` footer
   the major. Non-conventional commits are ignored for versioning.
2. CI (`.github/workflows/release-please.yml`) opens a **release PR** that bumps
   `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` and `src-tauri/tauri.conf.json`
   and writes the entry into `CHANGELOG.md`. Review and merge it.
3. The merge makes release-please tag `v<version>` and publish the GitHub
   release with the changelog notes; a build job in the same workflow then
   attaches `Valoradar_<version>_x64-setup.exe`, its `.sig` and the updater's
   `latest.json` to that release. (The build runs in the same workflow on
   purpose: events from `GITHUB_TOKEN` do not trigger other workflows.)

The updater manifest points at `releases/latest/download/latest.json`, so every
new release is immediately offered to running apps. Two prerequisites live
outside the repo:

- **Signing secret.** The build signs the updater artifacts, so the repo needs a
  `TAURI_SIGNING_PRIVATE_KEY` secret — the content of `~/.tauri/valoradar.key`
  (generated with `pnpm tauri signer generate`; the matching public key is
  already in `tauri.conf.json`). Without it the build job fails. An optional
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` secret covers password-protected keys.
- **Bootstrap.** Apps installed before the updater existed (0.1.0) must be
  replaced manually once; auto-update works from the first signed release on.
  The repo must stay public so the manifest fetch needs no auth.

The workflow also runs on demand (Actions → *release* → *Run workflow*).

## Development

```bash
cd src-tauri
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo test                       # 200 unit tests: parsers, cache TTL, auth, lockfile, wire, settings
cargo test -- --ignored live_    # 3 opt-in checks against a running, signed-in client
```


Frontend checks: `pnpm build` (runs `tsc --noEmit`), `pnpm dev`.

Commits follow Conventional Commits — CI (release-please) derives the next
version and `CHANGELOG.md` from them; see "Releasing" above.

Icons are generated, not hand-drawn: `node scripts/gen-icons.mjs`.

The footprint numbers in this README come from `pwsh scripts/footprint.ps1
-Seconds 120` (process tree working set, private bytes and CPU as a share of one
core) and `pwsh scripts/perproc.ps1 -Seconds 60` (per-process CPU time). Both need
the app running; both only read counters.


See `AGENTS.md` for conventions and the performance budget that any change must
respect.

## License

MIT — see `LICENSE`.
