# Valoradar

A lightweight, **read-only** Valorant lobby tracker for Windows. During agent
select and live matches it shows every player's rank, RR, level and recent form
in a click-through overlay, and it keeps your own rank, RR curve and match
history in a normal desktop window.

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

* Agent select and live-match overlay with all 10 players: agent portrait, Riot
  ID, rank badge + RR (+ last-game delta), account level, K/D over the last five
  games and win rate, allies left and enemies right.
* Dashboard with your own profile: rank, RR, peak, season wins, K/D, headshot
  rate, an RR graph, recent match history and settings.
* Region selection (EU / NA / AP / KR / BR / LATAM / PBE), overlay on/off,
  click-through on/off, screen corner, poll intervals.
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
* `unsafe` is forbidden crate-wide (`#![forbid(unsafe_code)]`).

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

Release build:

```bash
pnpm tauri build
# -> src-tauri/target/release/valoradar.exe
# -> src-tauri/target/release/bundle/nsis/Valoradar_0.1.0_x64-setup.exe
```

Build through the Tauri CLI, not `cargo build --release` directly: the CLI adds
Tauri's `custom-protocol` feature, without which the binary loads the dev server
URL instead of the bundled frontend.

## How it works

```
Valorant client
  %ProgramData%\Riot Games\Metadata\valorant.lockfile   (port, password, pid)
        │   re-read every cycle: the port changes on every client restart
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
        │   /match-history/v1/players/{puuid}                  -> match ids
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
| `endpoints` | every host, base URL and path; region/shard table |
| `lockfile` | locate, parse (JSON and colon formats) and poll the lockfile |
| `auth` | local session + tokens, expiry handling, 401 recovery |
| `http` | two pooled clients, precomputed header maps, scoped TLS bypass |
| `state` | the adaptive polling engine (offline / menu / agent select / match) |
| `roster` | pregame + core-game parsing, ally/enemy split, name resolution |
| `stats` | MMR, RR history, match history and match-detail parsing |
| `cache` | per-PUUID TTL cache, atomically persisted JSON |
| `assets` | valorant-api agents/tiers/maps, disk cache, offline fallbacks |
| `profile` | own profile, RR curve, match history |
| `settings` | persisted user settings |
| `shared` | snapshot/profile state, overlay visibility, diagnostics |
| `mock` | deterministic fake data for `--mock` |
| `commands` | the small IPC surface exposed to React |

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
* **Overlay window:** does not exist in the menu at all. The webview is built the
  moment agent select starts and **destroyed** when the phase leaves the match,
  so an idle Valoradar runs a single WebView2 and the overlay costs nothing.
* **Two HTTP clients for the whole process**, keep-alive reuse, TLS verification
  disabled only for `127.0.0.1`.

Budget: JS+CSS bundle under 200 KB gzipped, release binary + resources well under
15 MB. Actual values: **74 KB gzipped** (React + app code + CSS), a **4.65 MB**
`valoradar.exe` and a **1.86 MB** NSIS installer, plus the numbers in the table
below.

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
| Idle, VALORANT closed (offline) | 7 | 390 MB | 161 MB | 0.0 % | 0 TCP sockets, 0 requests |
| In menu, overlay webview torn down | 7 | 391 MB | 210 MB | 0.0 % | 1 state probe / 10 s |
| Agent select / in match, overlay shown | 8 | 466 MB | 202 MB | 0.28 % | roster + stats once per match |
| Agent select, mock driver pushing 2 updates/s | 8 | 466 MB | 210 MB | 0.9 % | – |

Notes:

* The 0.0 % rows are literally below the sampler's resolution: no 500 ms sample
  moved the process-tree CPU time by a reportable amount. Per-process sampling
  over 20 s shows WebView2's own housekeeping at ≤0.4 % of one core.
* The last row is a synthetic worst case: `--mock` re-emits the roster twice a
  second during agent select, while the real engine emits only when content
  changes. The 0.28 % row is the in-match plateau with the overlay rendered and
  nothing being fetched or animated.
* Almost all of the footprint is WebView2 itself (browser, GPU, network and
  renderer processes); the Rust process alone sits at 28 MB of working set. The
  overlay webview adds ~75 MB of working set and one process, and only while a
  game is on.
* Startup costs about 4 s of CPU once (WebView2 cold start + first render) — the
  numbers above are steady state.

## Borderless-windowed note

The overlay is an always-on-top, frameless, transparent, click-through window
(`set_ignore_cursor_events(true)`). For it to render **above** the game it must be
in **borderless windowed** mode (or windowed); exclusive fullscreen bypasses the
Windows composition path that overlays need, so the overlay will not be visible
there. Set *Settings → Video → Display Mode → Borderless* in VALORANT.

The overlay docks to a corner of the primary monitor (top-right by default, 18 px
inset) and never steals focus or the mouse.

## Configuration

* Settings: `%APPDATA%\app.valoradar.desktop\settings.json` (also editable in the
  app).
* Player cache: `%APPDATA%\app.valoradar.desktop\players.json`.
* Static assets: `%APPDATA%\app.valoradar.desktop\assets.json` (24 h TTL).
* Flags: `--mock` (fake data) — or `VALORADAR_MOCK=1`.

## Troubleshooting

| Symptom | Cause / fix |
| --- | --- |
| "waiting for the Valorant client" | The lockfile does not exist. Start VALORANT (the client, not just the launcher). |
| Ranks stay `Unknown` | Wrong region, or the Riot endpoints rejected the cached client version. Change the region in Settings, then Refresh. |
| Overlay invisible in game | The game is in exclusive fullscreen. Switch to borderless windowed. |
| Overlay is clickable / blocks aim | Enable *Click-through overlay* in Settings. |
| `401` in the log | Cached tokens expired; they are refreshed automatically on the next cycle. |
| Assets never load | valorant-api.com unreachable; rank names fall back to a built-in table and badge images are omitted. |

## Verification status

Verified on Windows 11 with the release build and with `pnpm mock`:

* the mock cycle drives menu → agent select → in match, the overlay webview is
  created on agent select, docks to the configured corner and is destroyed again
  in the menu (7 processes / 391 MB, versus 8 / 466 MB while it is shown);
* the overlay renders all 10 players with agent portraits, rank badges, RR,
  level, K/D and win rate, allies left and enemies right;
* the dashboard renders the profile card, RR curve, match history, settings and
  the diagnostics footer;
* `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`
  (83 tests) and `pnpm build` pass.

Not yet verified against the real game — the lockfile/auth/roster/MMR path is
unit-tested against recorded payloads and exercised only through `--mock` so far.
Run `pnpm tauri dev` with VALORANT open to confirm it end to end.

## Development

```bash
cd src-tauri
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo test          # 83 unit tests: parsers, cache TTL, auth, lockfile, settings
```

Frontend checks: `pnpm build` (runs `tsc --noEmit`), `pnpm dev`.

Icons are generated, not hand-drawn: `node scripts/gen-icons.mjs`.

See `AGENTS.md` for conventions and the performance budget that any change must
respect.

## License

MIT — see `LICENSE`.
