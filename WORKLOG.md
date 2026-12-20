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

---

## 2026-12-13 · Chunk 3 — Overlay polish, hotkey dispatch bug, app icon

**Overlay: one fact per row, and only for the reader.** Two additions, both
inside the existing grid so nothing reflows:

- The local player's row now carries the last match's RR change inline after the
  Riot ID (`+18` / `-12`, 11 px, tabular). It is the only row that gets it:
  ten more numbers would double the numeric weight of the panel and the row is
  the only place a delta is actionable. `src/overlay/Overlay.tsx`,
  `.vr-delta` in `src/styles.css`.
- Figures moved from `--vr-text-figure` (13 px, 400) to an explicit 14 px / 500
  in the ink colour. At 2× scaling the old weight disappeared into the navy;
  the new one matches the scoreboard's numerals without getting heavier than the
  names.

**Palette stayed at one accent.** `.delta-up` is ink, `.delta-down` is
`#FF4655` (`--vr-dash-win: var(--vr-ink)`). Wins are not green here, because
green does not exist in the 13.06 client; the only colour in a row is the rank
badge.

**The real bug this chunk: the overlay applied on the hook thread.** Symptom
after chunk 1 shipped: pressing the key logged the press but no window appeared,
once, intermittently — and on the first press of a session it never appeared at
all. Cause: `on_hotkey` called `apply_overlay()` directly from the
`WH_KEYBOARD_LL` callback. `LowLevelHooksTimeout` gives that callback a few
hundred milliseconds; creating/showing a window costs more than that on first
use, so the hook was dropped mid-call and the window work was performed off the
main thread, where Tauri's window APIs are not valid. Fix: the callback now only
flips the atomic and hands the work to the main thread
(`app.run_on_main_thread`). `src-tauri/src/shared.rs`.

**Injected `VK_TAB` cannot be tested in this environment.** Instrumenting the
hook showed `VK_TAB` from `keybd_event` never arrives at `WH_KEYBOARD_LL` while
`VK_A` does; Tab reaches focused windows normally, so it is the injection that
is filtered, not the hook. Verified the full path with `overlayHotkey: "A"`:
`KeyPress(KeyA)` → `target=54` → `on_hotkey(true)` → `apply phase=InMatch
down=true roster=10 visible=true`, screen capture visible while held and gone
after release, rect `2224,460 320x412`. Binding then restored to `Tab`. Names in
the picker are `KeyboardEvent.key` values (`Tab`, `A`, `Escape`), not codes
(`KeyA`), and unknown values are repaired to `Tab` by `Settings::sanitized`.

**Settings: "Replay setup" was a `.link`, i.e. an 11 px capital with no hit
area.** It is now a `.button ghost` with a hint under it, in a
`.settings__actions` row. `src/dashboard/SettingsPanel.tsx`. Same change gave
every other `.link` a 4 px pad with an equal negative margin, so the target grew
without moving the text (`src/styles.css`).

**Responsive.** At ≤1040 px the trend tiles keep four columns (stacked, they
were becoming a tall list of one number each) and the match table tightens its
columns so all eight survive to 880 px; at ≤820 px the tiles go to two columns
and the table drops to the compact set. Reviewed at 1236×859 and 880×620.

**Injected keys stopped reaching hooks altogether later in the session.** After
the release build, a hold of `A` produced no overlay; instrumenting the hook
showed the thread up and armed (`target=54`) but the callback never fired — and a
bare C# `WH_KEYBOARD_LL` probe installed from the same shell received nothing
either, for both `keybd_event` and `SendInput`. So the environment, not the app,
stopped delivering synthetic key events to low-level hooks (the session had been
idle for a long time; the input desktop still reports a foreground window). The
end-to-end hold remains verified by the earlier `A` run above, and nothing about
the code path changed between that run and the release build; `Tab` keeps its
documented caveat (injected `VK_TAB` was filtered even when the desktop was
active).

**App icon.** `src-tauri/icons/*` regenerated from a 1024 px master: chamfered
navy panel (`#0C1420`, 128 px cut at the client's angle), hairline edge, and
three ascending bars with 45° sheared tops in `#FF4655` over an ink rule. Not a
V: Riot's mark is a trademark even for an unofficial client, and a trend bar
reads at 16 px where a thin V turns to mush. `scripts/gen-icons.mjs` — the repo's
own generator — was rewritten to draw exactly this mark (it still emitted the
old rounded, gradient, cyan-arc icon), so the icon set is reproducible with no
external tools: `node scripts/gen-icons.mjs`. Mobile and macOS icon sets were
deleted — this is a Windows-only bundle.

**Deliberately skipped, with reasons.**

- *Party markers in the overlay.* The pipeline throws away `partyId` when it
  builds `Player` (the brief froze `src-tauri` logic), so the UI has no party
  signal to draw. Adding it means one field in `roster.rs` and one group key —
  the first item on the next chunk.
- *A per-player RR-delta column.* Half the rows have no last-match delta for the
  current act; a column of dashes is worse than no column.
- *Live-game verification.* No game in this session. The lockfile → session →
  rank path is covered by the 3 ignored `live` tests and was last confirmed by
  the user; everything else is exercised by `--mock`.

**Checks.** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test` (118 passed, 3 ignored live), `pnpm build` (83.31 KB JS + 6.29 KB
CSS gzipped), `pnpm tauri build` (release exe, size recorded in README).

**Files.** `src-tauri/src/shared.rs`, `src-tauri/icons/*`,
`src/overlay/Overlay.tsx`, `src/dashboard/SettingsPanel.tsx`, `src/styles.css`.

---

## Final summary — pass 1 (product shell)

The product surface now covers the whole journey, in the 13.06 client's own
language: a three-step first run that cannot dead-end, an overview built around
the player's own rank and RR, a match table that answers "what happened", a
per-agent breakdown, and settings where every control is wired.

| Area | Before | Now |
| --- | --- | --- |
| First run | Dashboard with an empty state | Region → scoreboard key → placement, each with a valid default, and "Replay setup" to redo it |
| Overview | Rank badge, 5 rows | Hero (78 px badge, RR, peak, session delta, K/D, HS%, WR, matches), hand-rolled RR chart with gridlines, four trend tiles, recent form |
| Matches | Flat list | Summary strip, eight-column table with outcome rules, per-agent card |
| Overlay | Fixed panel, no state | Hold-to-show on the scoreboard key, 30 px rows, ally/enemy split with a red enemy header, own-row highlight plus RR delta, muted dash for missing data, 150 ms fade |
| Settings | Region only | Region, three poll intervals, deep stats, keycap rebind, click-through, margins + "dock under kill feed", read-only system facts |
| Chrome | Default Tauri icon, 1080×720 | Drawn icon, 1220×820 / min 860×560, dark-only, no rounded corners anywhere |

Cost is unchanged: the overlay window stays hidden (not invisible) outside the
hold, so WebView2 is not drawing; the dashboard's polling is owned by Rust and
the React tree re-renders only when a payload actually differs.

**Next, in order.** (1) Party markers — parse `partyId` in `roster.rs`, group the
overlay rows by it, 2 px slate tick in the gutter. (2) A real RR-history store:
the chart currently draws the competitive-updates list, which is five points,
not an act's worth; an append-only local history file would fix that without
new requests. (3) Verify the lockfile → rank path against a live client with the
release exe, including the "session expired" banner. (4) A tray menu with
"show dashboard" and "pause overlay", which is the one Windows convention this
app is still missing.


---

## 2026-12-14 · Chunk 4 — Data bugs, mode registry, player profiles

**Scope.** Four wrong numbers (HS% 0, RR 0, map "UNKNOWN", agent "unknown"), a
mode-aware overlay, a single shared lookup module, and clickable player pages.

### Root causes, each confirmed against a real payload

Captured payloads live in `%TEMP%\riotraw\` (values.json for the MMR shape).
Every fix below is a parser fix, not a UI patch.

1. **HS% always `0`.** Shot counts are *not* in `players[].stats`. Riot reports
   them per round, per player, per victim:
   `roundResults[].playerStats[].damage[] = {headshots, bodyshots, legshots}`.
   The old code read a field that does not exist, so the sum was 0 and the UI
   printed `0%`. `stats::shots_for` now sums the damage array over every round;
   `MatchDetail::shots_known` records whether the payload actually carried shot
   data, and `hs_pct()` is `Option<f64>`. Verified live: 22 head / 33 body /
   4 leg → `37.3%`. When the array is missing (older match, spectator gap) the
   row renders a muted dash.

2. **RR showed `0`.** Since ~13.10 `competitiveupdates` returns the last N
   matches **regardless of queue**. Unranked entries (`abilitydraftarena`,
   `skirmish2v2`, deathmatch) carry `TierAfterUpdate: 0` and
   `RankedRatingAfterUpdate: 0`, and the graph plotted them, flattening the curve
   to zero. `stats::parse_rr_history` now keeps only ranked queues and carries
   the queue id per point; `RankInfo` gained `rr_known` / `delta_known` so a real
   `0 RR` (a player who just deranked to 0) stays distinct from "not reported".
   The overlay/dashboard print `–` for the unknown case, `0` for the real one.

3. **Map `UNKNOWN`.** `matchInfo.mapId` in every 2026 payload is a blueprint
   path (`/Game/Maps/Jam/Jam`, `/Game/Maps/AbilityDraft/AbilityDraft`), not a
   uuid, so the uuid-keyed table missed. `assets::parse_maps` now reads `mapUrl`
   plus `splash`, stores `MapAsset { uuid, name, splash, key }`, and the lookup
   normalises paths (`gamedata::key`: last path segment, no `_C` suffix,
   lowercased). Every match row keeps the raw `mapId` so a late asset load can
   re-resolve it.

4. **Agent `unknown`.** Not a mapping bug: the uuids resolved fine. The real
   cause was ordering — profile rows were assembled before the asset cache
   finished loading and were never rebuilt afterwards, so the first paint stuck
   at "unknown". `profile::remap` + `Shared::remap_profile()` run on asset load;
   `roster` and `players` re-resolve through the same module. Also filters
   non-playable entries (`isPlayableCharacter: false`) so a sentinel never wins a
   lookup.

### The shared lookup (`gamedata.rs`)

One module turns any alias — uuid, uppercased uuid, blueprint path, display name
— into an agent/map/tier. `GameData` is handed to the frontend **once** as a map
keyed by every alias, so React does one object read instead of re-implementing
the rules; `src/lib/gamedata.ts` loads it once per process and exposes
`agentOf` / `mapOf` / `tierOf` / `modeOf`. Unit tests use captured samples:
agents (13.11), maps (13.11), tiers (13.11) plus malformed input.

### The mode registry (`modes.rs`)

Data-driven on purpose: `queueID` → `gameMode` blueprint → `isRanked`, and an
unknown queue gets a prettified name (`future_mode_9000` → "Future Mode 9000"),
the generic columns and one log line (never a broken UI).

| Queue | Name | Ranked | Teams | Columns |
| --- | --- | --- | --- | --- |
| `competitive`, `premier` | Competitive / Premier | yes | 2 | RR · K/D · WR · HS |
| `unrated`, `swiftplay`, `spikerush`, `escalation`, `oneforall`, `retake`, `replication`, `skirmish2v2` | casual | no | 2 | LVL · K/D · WR · HS |
| `deathmatch`, `hurm` / `teamdeathmatch`, `gauntlet`, `snowballfight` | score modes | no | 2 (dm: none) | Kills · K/D · HS |
| `abilitydraftarena` | Ability Draft Arena | no | **no** (up to 8 `Team_N`) | Kills · K/D · HS |
| `custom` | Custom | payload | 2 | RR if ranked, else LVL · K/D · WR · HS |
| anything else | prettified id | payload | 2 | K/D · WR · HS |

Mode detection feeds three surfaces from one value: the overlay column set, the
rank-badge visibility (never shown in an unranked queue) and the dashboard's
current-match page. `ModeInfo.known` is what the engine logs once per queue.

### Overlay

Column widths come from a spec table (`COLUMN_SPECS`) and are injected as one
`--vr-grid` custom property, so a value swapping in can never change a width.
Ranked keeps the badge + RR; score modes drop the badge column entirely and show
`K · K/D · HS`; the free-for-all list is rendered without an allies/enemies split
(deathmatch has no teams). The overlay stays click-through — the "view in
dashboard" affordance is the dashboard's **Current match** tab, which lists the
same ten rows with party markers.

### Player profiles

`GET_PLAYER_PROFILE(puuid)` builds the page from the same read-only endpoints
(`/mmr`, `competitiveupdates`, `match-history` + `match-details`), with a 300 s
TTL cache and a pure `players::assemble` that is unit-tested against captured
payloads. The page shows hero (badge, RR, peak, K/D, HS%, WR), RR graph, most
played agents, recent maps and match history. Zero public data degrades to
dashes plus an empty state. Reachable from a current-match row and from the Riot
ID search box (the local directory of seen players — Riot has no public
name → PUUID endpoint).

### What was verified against real data vs. what is registry-only

* **Real payloads:** competitive, deathmatch and abilitydraftarena rosters; MMR;
  competitive updates (ranked + unranked entries); match details with shots.
* **Registry-only (no live capture available):** gauntlet, team deathmatch,
  snowball fight, escalation, oneforall, retake, replication. Their column sets
  are the conservative ones (score modes get kills/K/D/HS, casual get
  level/K/D/WR/HS), so an unverified mode cannot invent a number.
* **Mock covers:** all three cycles (competitive → deathmatch → arena), an
  incognito row, a brand-new account with no stats, a player with no shot data,
  two parties, and match history spanning competitive, deathmatch, unrated,
  `hurm`, arena and an unknown `future_mode_9000` queue.

### Deliberate omissions

* **`placement` column** exists in `StatColumn` for battle-royale-style payloads
  but no endpoint reports a placement today. No mode selects it, and if one ever
  does the cell renders a dash rather than a guessed rank.
* **Kills column** is the kill total over the loaded recent matches, not the
  single match's score: the core-game payload carries no per-match kill ladder,
  and inventing one would mean a per-player match-detail fetch — exactly the
  redundant request the performance budget forbids.
* **Overlay party markers** are omitted on purpose: at 320 px the gutter is the
  only free space, and a marker there competes with the agent icon. Parties are
  marked in the dashboard's current-match page instead.

### Verification harness

`VALORADAR_MOCK_QUEUE` and `VALORADAR_MOCK_HOLD` (documented in README) make a
screenshot run deterministic: one queue, no menu pause. A third variable that
pinned the panel open was **removed after one run**: during a live game it left
the panel permanently on screen, which is the exact failure the hold-to-look
design exists to prevent. Screenshots of the panel are taken through the
WebView2 debug port instead (`Page.captureScreenshot`), which never changes what
the player sees.

### Addendum — free-for-all geometry

A deathmatch lobby seats twelve, and twelve 30 px rows plus the header bands is
444 px: 12 px over the 40 % height budget at 1080p. Rather than clipping the last
two players or widening the panel, free-for-all lists use a 28 px row
(`--vr-row-height-ffa`): 12 rows + chrome = 420 px, inside the budget. The height
is now derived from the roster (`overlay_ui::natural_height_for` /
`place_for`), the window is re-laid out only when the row count actually changes
(`Shared::overlay_rows`), and two tests pin the numbers: a full twelve-player
deathmatch fits the budget, and a free-for-all panel still never reaches the
kill-feed zone at 720p, 1080p or 1440p.

**Verification status at time of writing.** Rust checks are green
(`cargo test` 147 passing, `cargo clippy --all-targets -- -D warnings`,
`cargo fmt`). The screenshot pass was paused because VALORANT was running
exclusively fullscreen on the review machine: an always-on-top window cannot be
composited there, and forcing one over a live game is exactly what this app must
never do. Screenshots are taken once the game is closed, with
`VALORADAR_MOCK_*` and a mock-only dashboard tab selector.

## Chunk 5 — screenshot review pass (data bugs, mode columns, profiles)

Three full passes over every screen in `--mock`, each captured through the
WebView2 debug port (`Page.captureScreenshot`, never by showing the window over
the game). Every finding below was found by *looking* at a capture, not by
reading code, and each one is fixed in this chunk.

### Fixed during the pass

| Symptom in the capture | Root cause | Fix |
| --- | --- | --- |
| Overlay header read `PLA / YER` | label cell narrower than the word, no `nowrap` | the name column has no header (the game has none either) and `.vr-cols` is `nowrap` |
| Own row showed `-19` in deathmatch, a mode with no ladder | delta rendered whenever `isSelf`, regardless of mode | delta gated on the mode's rank column |
| Unknown queue showed `LVL` | fallback pointed at `CASUAL` while the docs promised K/D · WR · HS | dedicated `GENERIC` column set, test asserts the exact set |
| Unknown queue logged nothing in mock | the once-per-queue log lived in the live engine loop only | `Shared::note_mode`, called by both drivers; one line per queue id, verified in the dev log |
| Maps list on the profile page showed grey placeholders | `PlayerPage` duplicated the map list instead of reusing `MapRoll`, and read `splash` straight off the payload | `PlayerPage` renders `<MapRoll/>`; `MapRoll`/`MatchTable`/`RecentForm` resolve through `gamedata` (`mapLabel`/`mapArt`) so a cache without art still shows the real map |
| `JAM` as a map name | the mock shipped a hand-written label for a real blueprint path | mock uses real paths (`/Game/Maps/Jam/Jam` = Lotus) and lets the lookup name it |
| Profile header `HEADSHOTS 2 %` | mock generated `total × 80…340 / 10 000` — a 0.8–3.4 % band | `total × 1800…4500 / 10 000` (18–45 %), matching the per-row values |
| RR line drew *over* the footer | `.graph-body` had no definite height, so the SVG's `height: 100%` fell back to the viewBox ratio (≈354 px) and painted past the card | definite 180 px height + `overflow: hidden`; the chart no longer grows to fill a tall grid row |
| Unranked hero showed a broken-image square and `–RR` | `RankBadge` rendered an empty `<span>` for tier 0, hero always printed the `RR` unit | tier 0 renders a chamfered plate with a dash at the requested size; the `RR` unit is hidden when the rating is unknown |
| Unranked profile drew an RR graph of 0–9 RR | chart rendered whatever history existed | an account without a rank gets `No ranked games yet` instead of a fictional ladder |
| Current-match table had a 300 px hole between AGENT and K/D | agent column was proportional (`0.9fr`) | fixed 150 px agent column, name takes the slack: name left, stats block right, like the scoreboard |
| Incognito player looked like a duplicated name | agent name filled the name cell *and* the agent cell with no marker | name in slate italic with an `INC` chip, agent column unchanged |

### Verification

* `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test` → **147 passing**, `pnpm exec tsc --noEmit`, `pnpm build`
  (87.4 kB gzip JS, 7.2 kB gzip CSS), `pnpm tauri build` (release).
* Overlay captured in five modes: competitive (RR · K/D · WR · HS, badges),
  deathmatch (K · K/D · HS, no badges, single list), team deathmatch
  (same columns, allies/enemies split), unrated (LVL · K/D · WR · HS) and an
  unregistered queue `future_mode_9000` (K/D · WR · HS, logged once).
* Dashboard: overview, matches, current match, a ranked profile, a brand-new
  unranked profile, settings.
* Panel composited over a real 2560×1440 VALORANT frame at the default
  placement (`x = 2560 − 16 − 320`, `y = 460`): the panel's rect
  (2224, 460 → 2544, 872) clears the measured kill-feed zone (y ≤ 400 at 1440p)
  and the optional FPS/packet-loss widget (y ≤ 440). At 1920×1080 the default is
  `y = 348`, below the 336 px reserve the tests pin.

### Deliberately not done

* **Act/episode labels on the RR graph.** They need `valorant-api.com/v1/seasons`
  (a fourth static fetch, a cache schema bump and act-boundary maths). The task's
  profile scope lists rank + RR graph, not act context, so the graph says
  `last 12 ranked games` and the peak is named instead. This is the next thing I
  would build: it turns the graph from "a line" into "this act, episode 9 act 3".
* **Hover detail on overlay rows.** The panel is click-through by design, so a
  hover state could never be read by the player. Detail belongs on the dashboard.
* **In-game hotkey test.** The hold-to-show path is covered by unit tests and the
  visibility event now re-syncs on webview mount (`getOverlayVisible`), but no
  automated test can synthesise a global Tab press without sending input to the
  desktop. Needs one human keypress in a real match.
* **Party markers in the overlay** (still dashboard-only): 320 px is the budget.

## Chunk 6 — real Gauntlet (Ability Draft Arena) data

Reported against a live match: *"the agent doesn't show up (icon should be
KAY/O), score does not show up, same goes for Result and RR."* Every claim was
reproduced against the real payloads (`/tmp` copies of `matchhistory.json` and
the match-details response) before touching code.

| Symptom | Root cause (verified) | Fix |
|---|---|---|
| Agent cell empty in a Gauntlet match | Ability Draft Arena hands out **clones**: the response carried `characterId 773f0c78-…`, a non-playable KAY/O duplicate (`isPlayableCharacter:false`; the playable KAY/O is `601dbbe7-…`). The asset fetch used `/v1/agents?isPlayableCharacter=true`, so the clone was simply not in the table | `endpoints::AGENTS` fetches **all** entries, playable or not; `assets` schema bumped to 2 so stale files (which lack the clones) are rebuilt on first launch |
| Result and score empty | Gauntlet is **8 teams of two** (`Team_1…Team_8`), one flagging `won:true`, each with `roundsWon`. The parser bailed out of anything that was not exactly two teams → no winner, no score | `stats::multi_team_result` compares the raw `teamId` strings (the `Team` enum collapses strangers into `Other`) and reads `won` / `roundsWon` from the player's own entry; the two-team path is untouched |
| RR always a dash | correct behaviour: `abilitydraftarena` has no ranked ladder, and `competitiveupdates` has no entry for those games. A dash, never a `0` | kept the dash; the RR column is only rendered for ranked queues |
| Queue shown as `unknown` for a core-game payload | core-game reports `ModeID` (`Bomb`) — competitive *and* unrated share it — and only agent select carries `queueID` | `modes` also reads `ModeID`/`ModeId`/`modeId`; `Engine.match_mode` remembers the explicit `queueID` from agent select for the rest of the match |
| First refresh after a cold start returned 404 for `/mmr/v1/players/{puuid}` | the static assets were being reloaded, so `client_version` was still empty when the first remote read went out; Riot rejects the fallback version with 404 | startup waits (≤5 s) for a resolved client version before the first poll; the assets cache is written with the version |
| `LEVEL –` on the hero | the profile payload has no level; the roster entry does | `HeroCard` falls back to `rosterLevel` from the current match |
| Match history hid `HS%` and the agent name | the dashboard table used the `compact` variant, which dropped the whole HS column and squeezed the agent name to 28 px | compact now keeps every column (HS included) with a 104 px minimum agent track |

### Verification

* `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test` → **151 passing**; `pnpm exec tsc --noEmit`; `pnpm build`
  (87.5 kB gzip); release build + NSIS installer.
* Live, prod mode, real account: match history renders `GAUNTLET / ABILITY
  DRAFT ARENA`, agent `KAY/O` with its portrait, scores `12 · 10 · 10 · 8 · 6 · 9`,
  K/D/A and **HS% 21 / 17 / 13 / 20 / 24 / 13** (previously all `0`), RR a dash.
* `--mock` with `VALORADAR_MOCK_QUEUE=abilitydraftarena VALORADAR_MOCK_HOLD=1`:
  overlay header reads `Ability Draft Arena · IN MATCH`, eight rows with agent
  icons and K/D · HS%; the current-match page lists the same eight players.

## 2026-12-14 · Chunk 7 — profile rework, match pages, real search

Two commits: `9381939` (Rust pipeline) and `7aff79f` (UI), plus the review fixes
in this chunk.

### What the Rust side gained

* **Assets schema 3.** `/v1/playercards` (1040 cards, only `smallArt` + `wideArt`
  kept: 376 kB on disk) and `/v1/weapons` (icon + category) join agents, tiers and
  maps. `parse_cards` / `parse_weapons` fall back to `largeArt`/`displayIcon` and
  drop entries with no art, so a malformed row can never render a broken image.
  `gamedata::card()` / `weapon()` are the only lookups the UI uses.
* **`matches` module.** A match is fetched once (`glz /match-details/v1/matches/{id}`),
  converted to a `MatchView` and stored as `data_dir/matches/{id}.json`. The view
  groups by the raw `teamId` (Gauntlet's `Team_1…Team_8` survives), puts the local
  team first, and only says "your team / enemy team" when there are exactly two
  teams and the mode is team-based; arena says `team N`. ACS is damage over rounds
  played (the payload has no ACS field), damage sums `roundDamage`, HS% comes from
  `roundResults[].playerStats[].damage`, observers are filtered out. Weapon kills
  are counted from `kills[].finishDamage` (top-level and per-round), keyed by the
  normalised weapon id and resolved through the asset table.
* **`henrik` module.** `StatsProvider` is an object-safe trait (`BoxFut`) so the
  live client and the mock are swappable. `Henrik` keeps one pooled client, sends
  the key in `Authorization`, retries a `429` once honouring `retry-after` (capped
  at 3 s) and maps every failure to a stable code: `no-key`, `not-found`,
  `bad-key`, `rate-limited`, `transport`. `ReplyCache` is persisted
  (`henrik-cache.json`, 200 entries) with TTLs: account 24 h, MMR 15 min, stored
  matches 10 min. The key lives in its own `henrik.json` and is never serialised
  back to the UI.
* **`http`** gained a third pool for external hosts, and `external_get` returns
  `{status, retry_after, remaining, body}` so `401`/`404`/`429` are data, not
  errors.
* **Own profile** now computes peak tier, the player card (loadout →
  `Identity.PlayerCardID`, falling back to the newest stored match) and agent/map/
  weapon roll-ups from the incremental match store.
* **Mock provider** answers with documents shaped exactly like the live API:
  names `ghost`/`missing` → not found, `ratelimit` → 429, `newbie` → an account
  with zero matches. Mock mode also seeds an in-memory key (`mock-key`) so the
  keyed paths stay exercised; clearing it in Settings reaches the real `no-key`
  state without a fake secret ever being written to disk.

### Endpoint discrepancies handled

| Assumption | Reality | Handling |
| --- | --- | --- |
| `mmr.currenttier` is enough | the payload splits current tier, `ranking_in_tier`, `highest_rank.tier`, per-season wins and `mmr_change_to_last_game` | each field is read separately; a missing one stays `null` and renders a dash |
| stored matches carry RR | they carry rank, K/D/A and shots, **no RR delta** | the RR column is dropped on community profiles instead of printing dashes |
| a match has one `red`/`blue` pair | arena modes have up to eight teams | teams are grouped by raw id; the summary compares ids |
| `ACS` exists in the payload | only damage per round does | ACS = Σ damage / rounds played |
| player cards are on the account | they are on the **loadout** (`/personalization/v1/players/{puuid}/playerloadout`) | loadout first, newest stored match as fallback |
| a key is a key | the server is the authority, but an obviously truncated paste is not worth a round trip | `key_looks_valid` (≥ 8 chars, no whitespace) rejects it locally with an actionable message |

The HenrikDev response shapes were written from the published v1/v2/v4 docs and
the field names the console exposes; **no live key was available**, so every field
is parsed defensively and the parsers are unit-tested against captured-shaped
samples. This is the one thing in this chunk I could not verify against the real
service.

### UI work (this pass)

* **Hero** (`dashboard/hero.tsx`): one model built from either the own profile or
  a `PlayerProfile`, so both pages render the same component. Wide card art is a
  flat backdrop (`opacity .34`, `saturate .8`, no gradient, no blur, no shadow);
  the avatar is the card's small art, with the player's initial + a red tick when
  no card is known. Rating cells are fixed at 158 px so "ASCENDANT 2" fits, and
  the peak cell never prints a fake number.
* **Match page**: map splash hero, outcome + score, two team cards with the
  scoreboard's own column order (agent · player · rank · level · K/D/A · K/D ·
  HS% · ACS · damage), a totals row per team, and colour only on the enemy header,
  win/lose and the own row.
* **Search**: the panel is a real dropdown with a red-tinted lookup row for a full
  `name#tag`, the local directory below it and a region selector at the bottom.
  Navigating away blurs the input and closes the panel; tab changes also reset the
  scroll position.
* **Global search settings**: write-only password field with save/clear, state
  copy ("Key saved", "Key cleared", "That key is too short…"), the Discord hint and
  the region-scoping note.
* **No-key dead end removed**: the failed profile shows what happened plus an
  "Unlock global search" card with a button into Settings.
* **Live / current-match tab**: ranks the way the overlay shows them, and the level
  when the mode has no ladder (the cell is never empty).

### Screenshot review (mock, 1440×900 / 1280×800 / 320×412)

Reviewed: overview, matches, current match (Deathmatch + Unrated/competitive),
match page, own profile, searched community profile, brand-new account, no-key,
not-found, rate-limited, settings, overlay in Unrated agent select and Deathmatch.

Issues found and fixed in this pass:

1. The roll-up cards were auto-placed **after** the match history (the overview
   grid had no rows left) — placed explicitly: chart + trends, then agents/maps,
   weapons/recent form, match history.
2. The graph card stretched over two rows and left a 140 px hole under the line —
   the chart now spans one row and the card hugs its content.
3. Weapon shares in mock were a descending ladder (100 %, 85 %…) — computed from
   kills over total kills like the real roll-up.
4. The agent column absorbed all slack in the match table, pushing the agent name
   into the middle of the card — the map track is fixed, the agent track flexes.
5. The empty RR card was a 270 px dashed box on a community profile — now a single
   paragraph and `min-height: 0`.
6. The API-key input rendered with the platform's native chrome — it now shares the
   `field` control styling.
7. Clearing the key claimed "Key saved" — separate "cleared" state.
8. Mock profiles had no card art (an empty avatar plate) — mock picks a stable card
   from the asset table.
9. MapRoll had no column labels — a legend row now names games and win rate.
10. The mode title in the overlay title bar was mixed case — uppercase, tracked,
    condensed like every other panel header.

### Verification

* `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test --lib` → **169 passing**; `pnpm exec tsc --noEmit`; `pnpm build`
  → 91.4 kB gzip JS, 8.5 kB gzip CSS.
* Mock run (`VALORADAR_MOCK_HOLD=1`, CDP screenshots at fixed viewports): every
  screen above, including the four failure states and the zero-match account.

### References actually fetched

**None in this pass.** No external page was fetched for this chunk: the design
tokens (`design-tokens.css`) and their measurements from the Patch 13.06 boards
already exist in the repo and were reused verbatim, and the only network calls were
the Riot local API and `valorant-api.com` (assets). I did not want to invent new
values for the hero, match page or search — every new component is built from the
existing tokens: canvas/panel/bar fills, the 10 px chamfer, 0.12 hairlines, the one
red accent, Barlow Condensed caps and tabular numerals.

### Deliberately not done

* **Round-by-round timeline** under a match page. The stored `MatchView` has no
  per-round winner list; adding one means a cache-schema bump and a second fetch
  path for every stored match. The page is honest without it.
* **Per-act RR context on community profiles.** The provider returns a season
  summary, not a per-match curve; plotting it would imply data that does not exist.
* **Live verification of HenrikDev.** Needs a real key; the parser is defensive and
  unit-tested, and every failure code has a designed state.
* **Weapon icons for community profiles.** Their stored matches do not carry
  weapon kills, so the card explains the source instead of showing a fake list.

### Next

1. Verify the three HenrikDev endpoints against a real key and pin the field names
   with captured fixtures.
2. Round timeline + act boundaries on the RR graph (`/v1/seasons`).
3. A "compare with me" strip on player profiles (RR gap, K/D gap) using only local
   data.

### Addendum — key state and popover dismissal (post-review fix)

Two defects surfaced only when the whole flow was driven with real input events
instead of synthetic `click()` calls:

* **Mock mode lied about the key.** `Meta.henrik_configured` was
  `mode == "mock" || !key.is_empty()`, so clearing the key in Settings left the
  UI claiming search was live while `players::document` correctly refused the
  lookup — a "Look up in EU" row that produced an error. The mock seed is now
  written in memory only when `henrik.json` does not exist, and the flag reads
  the stored key in both modes. Clearing a key persists across restarts and the
  `no-key` state is reachable in mock again.
* **The search panel outlived its view.** It lives in the header, which is not
  remounted on navigation, and the rows call `preventDefault()` on `mousedown`
  to keep the caret in the input — so focus never moved and `onBlur` never ran.
  The panel now closes on `Escape` and on any `pointerdown` outside the box
  (capture phase, so navigation wins), and the "needs a key" row closes the
  panel before opening Settings.

Verification after the fix: typed `Pulse#EUW` with real CDP input events, the
row read "LOOK UP IN EU", Enter opened the community profile, and pressing the
Settings tab dismissed the panel instead of leaving it floating over the form.
`tsc --noEmit` and `pnpm build` (91.65 kB gzip JS, 8.57 kB gzip CSS) stayed green.

## 2026-12-14 · Chunk 8 — focus-gated overlay, conditional tab, Store page

Three changes, one commit each on request but landed together because the store
page needed the same asset schema bump the focus work did not.

### 1. The overlay hotkey is gated on the game having the foreground

**Why.** The scoreboard key is observed system wide (`WH_KEYBOARD_LL`), so before
this chunk pressing Tab in Discord, in a browser or on the desktop painted the
panel over whatever the player was looking at. The overlay is only meaningful over
the game, so the key handler now asks the window manager one question first.

**How.** New module `src-tauri/src/focus.rs`:

* `game_focused()` calls `GetForegroundWindow`, then `GetWindowTextW` and
  `GetClassNameW` into two stack buffers (no heap allocation, no handle opened, no
  process touched) and matches the pair with `is_game_window`.
* `is_game_window(title, class)` is the pure, unit-tested part: the title must
  contain `VALORANT` and the class must be empty or contain `UnrealWindow`.
* `Shared::on_hotkey` returns immediately on a key-down when `!game_focused()`, so
  a press anywhere else does nothing at all — no window creation, no state change.
* A `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` thread hides the panel the moment
  another window takes focus (`Shared::on_focus_lost`), because the key-release
  event is not guaranteed once the game is in the background. The hook is
  event-driven: it costs nothing while the foreground does not change.

**The class string is not `UnrealWindow`.** Enumerating windows while the real
client was running (2026-12-14) reported class `VALORANTUnrealWindow` — a packaged
Unreal build reports the bare name, Riot's ships the prefixed one. The matcher is
therefore a case-insensitive *substring* on both halves, and the unit test pins the
live value. Without this the gate would have refused every real press.

**The one `unsafe` exception.** Three Win32 getters cannot be called safely. The
crate lint moved from `#![forbid(unsafe_code)]` to `#![deny(unsafe_code)]` in
`lib.rs`/`main.rs` and `focus.rs` opts in with a module-level
`#![allow(unsafe_code)]`. A Cargo `[lints.rust]` level would not have worked: Cargo
passes it as a command-line `-D`, which an inner `allow` cannot lift. AGENTS.md and
the README document the exception and its bounds.

Verification: unit tests for the matcher (including the live class string); a
harness window (registered Win32 class `VALORANTUnrealWindow`, title `VALORANT`)
plus real OS key events through `keybd_event`, confirming a press with the app
focused leaves the overlay hidden; user-confirmed in a live game. The positive path
was not driven by synthetic keystrokes *into the game* on purpose — sending input
to VALORANT is forbidden even for a test.

### 2. `Current match` only exists while a lobby does

`Dashboard.tsx` filters the tab list down to `Overview · Matches · Store · Settings`
unless the phase is `agent_select` or `in_match`, and an effect closes the live page
if the phase leaves the match while it is open. Sub-pages opened from the live page
(`backTo`) fall back to the overview instead of a tab that no longer exists, so a
finished game can never leave yesterday's roster on screen. Verified by polling the
tab strip through a full mock cycle: `IN MENU → Overview|Matches|Store|Settings`,
`AGENT SELECT`/`IN MATCH → …Current match…`.

### 3. Store page

**Data.** `src-tauri/src/store.rs` (new), three read-only `GET`s:

| Endpoint | Use |
| --- | --- |
| `pd /store/v2/storefront/{puuid}` | `SkinsPanelLayout` (4 offers + timer), `FeaturedBundle`, `BonusStore` |
| `pd /store/v1/prices` | fallback VP price by offer id |
| `pd /store/v1/entitlements/{puuid}` | owned items for the "Owned" state |

Paths live in `endpoints::path` with everything else.

**Shape notes that cost time.** Offers carry **skin level** uuids, not skin uuids,
so `Assets` gained a `skins` map keyed by level (name and art from the parent
skin) built from `/v1/weapons` — no second `/v1/weapons/skinlevels` request.
`FeaturedBundle` has no bundle total in v2: prices are summed from
`Items[].BasePrice`/`DiscountedPrice` and left at 0 (rendered as a dash) when the
payload omits them, rather than inventing a number. `BonusStore` is simply absent
outside an event, which is treated as "no Night Market", not an error. The asset
schema is now 4 (skins + `/v1/bundles`).

**Caching.** `store.json` in the app data dir, keyed by PUUID and valid until
Riot's own `SingleItemOffersRemainingDurationInSeconds` runs out. Reopening the page
inside a rotation is served from disk with zero requests; the Refresh button passes
`force = true`. The countdown is one memoised component that skips its tick while
`document.hidden` — the cards never re-render.

**UI.** New `src/dashboard/Store.tsx` and a `Store` tab: page head with the
rotation countdown, four offer cards (art, name, VP price, discount marker, "Owned"
replacing the price like the game does), a wide featured-bundle card with item
count and its own timer, and a Night Market section that is not rendered at all
when Riot is not running one. Failure states share the page head: "Start VALORANT
to load your store" for `no-session`, a generic retry otherwise. All colours,
clips and type come from `design-tokens.css`; no gradient, no shadow, one accent
(the Night Market tick, the discount figures).

Mock: `VALORADAR_MOCK_STORE=regular|night|offline` selects the fixture, built from
the real skin and bundle tables so the cards render the same components, art and
fallbacks as live data.

### Verification

* `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --lib`
  → **184 passing** (15 new store tests, 3 focus tests); `pnpm exec tsc --noEmit`;
  `pnpm build` → **93.2 KB gzip JS, 9.3 KB gzip CSS**.
* Screenshot review at 1440×900 and 1280×800: store with Night Market, store
  without it, store offline, settings with the new "Game focused" row, the tab strip
  in menu vs. in match. Three issues fixed after looking at them: the bundle had no
  timer, the owned marker was a corner chip instead of replacing the price, and the
  offline state used a different page header from the loaded state.

### Deliberately not done

* **Bundle total from the client's discount maths.** Riot computes it and does not
  expose it; summing items is the honest approximation and shows a dash when the
  payload has nothing.
* **A live Night Market capture.** None was running, so the fixture is shaped from
  the documented `BonusStore` payload and unit-tested; noted as unverified.
* **Precise "armed" state in the status bar.** `Diagnostics.gameFocused` is a read
  at diagnostics time (on snapshot revision), not a live indicator; the settings
  row says so honestly.
* **Auto-hiding the panel when the *store* is open.** Unrelated to the game state;
  the hotkey gate already covers it.

### Next

1. Capture a real `BonusStore` payload during an event and pin the fixture.
2. Show the bundle's item list on hover/expansion (needs `FeaturedBundle.Bundles[]`).
3. Surface the entitlement count per weapon in the store (owned skins per gun).

## 2026-12-14 · Chunk 9 — rank badge beside the Riot ID in the overlay

**Request.** "In the Tab overlay, add the small rank icon next to the player
username."

**Root cause.** The badge existed, but it had its own 22 px grid track between
the flexible name cell and the RR column. Because the name cell is `1fr`, the
badge was pushed to the right edge of that track — visually attached to the RR
number, roughly 100 px away from the Riot ID, which reads as "no rank icon next
to the name".

**Change.**

* `src/overlay/Overlay.tsx`: the 18 px `RankBadge` now renders *inside* the name
  cell, immediately after the text and before the own-row RR delta. The grid
  template lost its badge track (`20px minmax(0, 1fr) <stats…>`), and
  `ColumnLabels` lost the matching empty placeholder, so header and rows stay
  1:1.
* `src/styles.css`: `.vr-name` became a flex line (`gap: 6px`, `min-width: 0`);
  the new `.vr-name__text` owns the ellipsis, so a long Riot ID truncates while
  the badge keeps its footprint. `.vr-badge-dash` reserves the same 18 px slot
  when a ranked-mode player has no reported tier, so names still start at one x
  position across rows. `.vr-delta` margin 7 px → 1 px (the flex gap owns the
  spacing now).
* No Rust change: panel width, row height and the column widths are unchanged,
  and `overlay_ui::place` never modelled the badge track.

**Consequences reviewed on screenshots** (`--mock`, `VALORADAR_MOCK_HOLD=1`):

* Competitive, 10 players: badge sits 6 px right of the Riot ID, RR column keeps
  its tabular alignment; the own row reads `Nova ▮▮ -19`.
* A player with no rank (Echo) keeps the badge slot as a muted dash and its RR
  cell as a dash — no empty cell, no zero.
* Deathmatch (`VALORADAR_MOCK_QUEUE=deathmatch`): no badge at all, no leftover
  column, `K · K/D · HS` unchanged — so the rank-less modes did not grow a gap.
* Long Riot IDs truncate with an ellipsis and never collide with the badge.

**Live check (release build, real game, Ability Draft Arena).** The overlay page
was read through the WebView2 dev port while the user was mid-match:
`--vr-grid = "20px minmax(0, 1fr) 30px 34px 32px"`, header labels `K · K/D · HS`,
five cells per row, `panel.scrollWidth == panel.clientWidth == 320` — no stat
column is clipped, and HS% is the last cell in the score modes exactly as in the
ranked set. The panel has three columns because the queue is not ranked; the
badge never was a stat column.

**Open item found in that live check.** Ability Draft Arena seats **16** players,
while `MAX_FREE_FOR_ALL_ROWS` / `MAX_FREE_FOR_ALL` is 12 (sized for a twelve-seat
deathmatch), so the last four rows of a 16-player arena lobby are not drawn.
Fixing it needs tighter 16-row geometry (~21 px rows) or a scrolling list, and
both touch the Rust height budget and its tests — left out of this chunk on
purpose, recorded under Next.

**Follow-up, same day: the badge was invisible in the arena.** The user was
mid-match in Ability Draft Arena — `K · K/D · HS`, no badge — and reported the
icon missing. The row only rendered a badge when `gameMode.ranked` was true, a
rule inherited from the chunk-5 spec ("hide the rank badge in modes without
ranks, e.g. Deathmatch"). The live payload disproved that premise: every arena
player carried a tier (`Silver 3`, `Platinum 2`, `Diamond 1`, …, badge icon
present). A tier is a property of the *player*, not of the queue, so the badge
now renders whenever the tier is known, in every mode, while the **RR column**
stays mode-gated and the own-row RR delta stays ranked-only. Only a ranked queue
still spends a muted dash on a tier Riot has not reported yet; an unranked queue
renders nothing in that slot — no phantom dash, and no shift, because the badge
lives inside the name cell. Mock deathmatch now shows nine badges in a ten-row
lobby; Echo has no reported tier and correctly shows nothing.

**Checks.** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test --lib` → 184 passing; `pnpm exec tsc --noEmit`; `pnpm build`
→ 93.18 kB gzip JS, 9.37 kB gzip CSS; `pnpm tauri build` release exe relaunched.

**Deliberately not done.**

* Widening the badge to 20 px (the icon size) — at 18 px it reads as a glyph
  next to the name instead of a second avatar, which is what the client does.
* A tooltip on the badge-placeholder dash: the overlay is click-through, so a
  hover title can never be reached. The `rank-badge-empty` plate already carries
  `title="Unranked"` for the tiers that do reach it.

---

## 2026-12-18 · Chunk 10 — Android companion build (Riot Sign-On)

**Goal.** Ship an Android target of the same app, authenticated with Riot's
SSO, as a companion to the PC client. Full parity is impossible by platform
reality: Android has no local Riot Client (no lockfile, no `127.0.0.1` API),
no overlay window over another app and no passive global keyboard hook.

**Scope decided with the user.** Full companion feature set — live
agent-select/match state, roster ranks, profile/RR graph, match history,
store — while the app is foregrounded; the RSO flow built config-ready
because no Riot-approved client exists yet; the undocumented `pd`/`glz`
endpoints stay in use with the RSO token (explicitly accepted risk: the same
endpoints the desktop build already calls with local-client tokens).

**The key architectural finding.** Only two requests ever hit the local
client (`/chat/v1/session`, `/entitlements/v1/token`); every probe, roster,
MMR, match and store call already goes to the remote `glz`/`pd` hosts through
`wire`. The lockfile's only real job is supplying tokens — so Android needed
a new token source, not a new engine.

**Design.**

- `auth.rs`: `AuthState` is keyed by a generic source key (`port:password`
  for the lockfile, `rso:{puuid}` for RSO) instead of the lockfile itself,
  plus an `AuthSource` enum. `Shared::auth` stays the single credential
  store, so `profile`, `store`, `players`, `matches` and the engine's 401
  handling work unchanged on both sources.
- `rso.rs` (new): authorize URL with a CSRF nonce, deep-link callback parsing
  (state echo enforced), authorization-code and refresh-token exchange
  (`Wire::post_form`, HTTP Basic), entitlements JWT exchange, own Riot ID
  from the official account API (`{cluster}.api.riotgames.com/riot/account/
  v1/accounts/me`), PUUID from the id token, session persisted in
  `rso-session.json`. The config (`rso.json`) is write-only from
  Settings → Riot Sign-On; without it every entry point answers
  `not-configured`.
- `state.rs`: the tick's credential step dispatches on `AuthSource`
  (`acquire_lockfile` / `acquire_rso`); the RSO path mirrors tokens into
  `Shared::auth` and polls only while `Shared::active` (the frontend reports
  `visibilitychange`). `VALORADAR_AUTH=rso` exercises the flow on desktop.
- Platform gating follows the `focus.rs` stub pattern: `hotkey.rs` (rdev has
  no Android backend) and the new `overlay_window.rs` (moved out of
  `shared.rs`) compile to inert stubs under `cfg(target_os = "android")`;
  `rdev` became a `cfg(not(target_os = "android"))` dependency.
- `lib.rs`: `android_main` carries `#[tauri::mobile_entry_point]` (zero-arg;
  the macro generates the `start_app` symbol the CLI validates plus the JNI
  bindings) — without it the APK build fails library validation even though
  the `.so` links fine.
- Frontend: `SignInPanel` (setup form / sign-in / signed-in card, rendered
  only when `meta.authMethod === "rso"`), an RSO section in Settings,
  onboarding reduced to the region step on RSO, desktop banners gated off,
  the foreground flag reported from `store.ts`, a phone layout block in
  `styles.css`.
- Android scaffold: `tauri.android.conf.json` (identifier
  `app.valoradar.mobile`), `tauri android init`, the deep-link intent-filter
  in the manifest, mipmaps from the repo's own icon renderer at 1024 px.
  `gen/android` is now **committed** (`.gitignore` narrowed to keep
  `local.properties` and build outputs out) because the intent-filter is
  load-bearing and `android init` wipes manual edits.

**References fetched.** Henrik-3's RSO gist (authorize/token contract,
Basic-auth code exchange, `openid` + `offline_access` scopes, userinfo) and
Luc1412's auth-flow gist (entitlements exchange shape); tauri-plugin-deep-link
2.6.3 and tauri-plugin-opener 2.7.3 sources for the exact Rust APIs
(`deep_link().on_open_url`, `event.urls()`, `open_url(url, None::<String>)`);
tauri-macros 2.8.1 `mobile.rs` for the entry-point contract.

**Verification (2026-12-18).**

- Host: `cargo check --all-targets`, `cargo clippy --all-targets -- -D
  warnings`, `cargo fmt --check`, `cargo test` — **200 passed, 0 failed**
  (3 opt-in live ignored); `pnpm build` — **94.31 kB JS + 9.45 kB CSS
  gzipped** (budget 200 kB).
- Android target: `cargo check --target aarch64-linux-android` passes with
  NDK 29 (whole crate: tauri 2.13, both plugins, rustls/ring), and the
  release `.so` for aarch64 links.
- APK build: **succeeded** — `pnpm tauri android build --apk -t aarch64 --ci`
  produced `app-universal-release-unsigned.apk` (8.9 MB, unsigned pending a
  release keystore) once the mobile entry point existed; the first attempt
  failed library validation without it (addendum below).
- Not verified: the RSO flow against Riot's real servers (no approved client
  yet — everything is unit-tested against captured-shaped fixtures and
  answers `not-configured` without one), on-device behaviour, and the deep
  link on a physical device or emulator.

**Deliberately not done.**

- Region detection from token claims (no documented claim carries it;
  the Settings region is the source, as on desktop).
- Android keystore storage for the refresh token (app-private sandbox for
  now; hardening follow-up).
- Background polling / match-start notifications (Android background limits
  and Play policy; foreground-only by design).
- A full mobile visual redesign (one phone layout block; the dashboard
  remains desktop-first above 560 px).
- iOS (no target, no toolchain; the cfg gates use `target_os = "android"`).

**Files.** `src-tauri/src/rso.rs` (new), `src-tauri/src/overlay_window.rs`
(new), `src-tauri/src/{auth,state,shared,commands,lib,endpoints,error,http,
wire,util,hotkey}.rs`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`,
`src-tauri/tauri.android.conf.json` (new), `src-tauri/gen/android/` (new,
committed), `src/dashboard/SignInPanel.tsx` (new),
`src/dashboard/{Dashboard,SettingsPanel,Onboarding}.tsx`,
`src/lib/{api,types,store}.ts`, `src/styles.css`, `AGENTS.md`, `README.md`,
`.gitignore`, `WORKLOG.md`.

**Addendum — the APK build needed the mobile entry point.** The first build
compiled and linked the aarch64 `.so` but failed validation: "does not
include required runtime symbols … missing the tauri::mobile_entry_point
macro usage". The macro must sit on a **zero-argument** function (it
generates `_start_app`, which calls it with no args), so `run(mock: bool)`
could not carry it directly; `lib.rs` gained a cfg-gated `android_main`
wrapper that reads `VALORADAR_MOCK` from the environment, exactly like
`main.rs` does on desktop. Second build: APK assembled in ~4 minutes
(release `.so` 7.3 MB, APK 8.9 MB unsigned).

---

## 2026-12-18 · Chunk 11 — CI releases (version tag → GitHub Release with the .exe)

**Goal.** Publish the Windows installer through GitHub Actions on version tags,
using Tauri's recommended version management.

**Research.** Tauri's config schema: `version` in `tauri.conf.json` is the
recommended source of truth (Cargo.toml is only the fallback). The official
`tauri-apps/tauri-action` (now `@v1`) builds on a runner and creates or updates
a GitHub Release, resolving the `__VERSION__` placeholder from the config.

**Setup.**

- `.github/workflows/release.yml`: triggers on `v*` tag pushes and
  `workflow_dispatch`; `windows-latest` runner; setup-node (lts),
  `pnpm/action-setup` (v12, matching the local toolchain and lockfileVersion
  9.0), `dtolnay/rust-toolchain@stable`; a guard step **fails the build when
  the pushed tag does not equal `v<tauri.conf.json version>`**; then
  `pnpm install --frozen-lockfile` and `tauri-action@v1` (tag/release name from
  the resolved tag, `generateReleaseNotes`, `contents: write`).
- `scripts/bump-version.mjs`: syncs `tauri.conf.json` + `Cargo.toml` +
  `Cargo.lock`. Tested on copies: bumps all three, refuses no-op runs and
  invalid semver.
- README "Releasing" section and AGENTS.md command entries document the flow.

**Verification (2026-12-18).** Pushed tag `v0.1.0`; run #1 passed every step
(including the tag/version guard and the frozen-lockfile install) and published
release **Valoradar v0.1.0** with `Valoradar_0.1.0_x64-setup.exe` (2.33 MB):
https://github.com/spxnso/valoradar/releases/tag/v0.1.0 — about 10 minutes on
the hosted runner (release profile + LTO).

**Not done.** Android APK in CI (needs SDK/NDK setup actions; the local APK
build is documented in chunk 10 instead). Installer signing (needs a code
signing certificate; the .exe is unsigned, same as local builds, so SmartScreen
will warn on first run).

**Files.** `.github/workflows/release.yml` (new), `scripts/bump-version.mjs`
(new), `README.md`, `AGENTS.md`, `WORKLOG.md`.

---

## 2026-12-18 · Chunk 12 — Auto-updates, overlay PEAK column, release-please versioning

**Goal.** (1) Signed in-app updates for Windows, tied into the release CI.
(2) The overlay shows rank next to the Riot ID, K/D, HS% and PEAK with icon.
(3) Run the mock app. (4) Added mid-task by the user: a changelog system via
release-please, Conventional Commits from now on, a real versioning system.

**Overlay columns (user decision).** The panel is fixed at 320 px and ranked
rows already carried RR · K/D · WR · HS (name cell ≈ 104 px after gaps), so a
fifth stat column would truncate every Riot ID. The user picked
**RR · K/D · HS · PEAK**: win rate left the overlay rows (it stays on the
dashboard) and every mode's column set gained the peak badge — `RANKED =
[Rr, Kd, Hs, Peak]`, `CASUAL = [Level, Kd, Hs, Peak]`, `SCORE_ONLY = [Kills,
Kd, Hs, Peak]`, `GENERIC = [Kd, Hs, Peak]`. `PlayerView` gained `peak_tier` /
`peak_icon` / `peak_color` (built in `shared::build_view` from the same tier
asset lookup as the current rank, gated on a real tier); the overlay renders
the peak as a 16 px `RankBadge` in its own labelled 32 px column
(`StatColumn::Peak`) so it can never be confused with the current-rank badge
beside the name. `PLAYER_KEYS` and `DEFAULT_MODE` in `store.ts` updated.

**Auto-update design.** `tauri-plugin-updater`, desktop target only (no mobile
backend; Android stubs report `supported: false` and the UI says updates come
from the store). The manifest URL lives in `endpoints::UPDATE_MANIFEST` and is
injected at runtime via `app.updater_builder().endpoints(...)` — rule 4 holds.
The public key lives in `tauri.conf.json` (`plugins.updater.pubkey`) because
the plugin requires it there; `windows.installMode: "passive"` stages updates
for the next restart, never mid-game. `bundle.createUpdaterArtifacts: true`
(v2 artifacts: the NSIS setup.exe itself is re-used + a `.sig`). New module
`updater.rs` with `check` / `install` / `check_on_startup`, commands
`check_update` / `install_update` (mock mode answers offline via
`mock_status`), events `valoradar://update-status` (once per launch, available
or not), `valoradar://update-progress`, `valoradar://update-installed`. One
manifest probe per launch, never a timer; failures only reach the log. Frontend
stays dumb: an `updateStore` slice, an `UpdateBanner` in the banner stack and
an Updates card in Settings, driven from the dashboard root through
`UpdateControls` props. No JS updater bindings added. Signing keypair
generated with `pnpm tauri signer generate -w ~/.tauri/valoradar.key -p ""
--ci`; the private key never entered the repo or this log.

**Release-please versioning (user request).** `release-please-config.json`:
single package at `src-tauri`, release-type `rust` (bumps Cargo.toml **and**
Cargo.lock natively — verified in the strategy source), `include-component-in-tag:
false` so tags stay `v<semver>`, `changelog-path: "/CHANGELOG.md"` (leading
slash = repo root per release-please's `addPath` contract; `../` is rejected),
extra-files updates `tauri.conf.json` `$.version` via GenericJson (paths are
package-relative), changelog sections hide chore/docs/ci/test/refactor.
`.release-please-manifest.json` anchors 0.1.0; `CHANGELOG.md` seeded with the
0.1.0 entry. `.github/workflows/release-please.yml` **replaces** `release.yml`:
on push to main release-please opens/updates the release PR; on merge it tags
and publishes the release, and a build job in the SAME workflow (GITHUB_TOKEN
events do not cascade) attaches the installer + .sig + latest.json, passing
release-please's own `body` output back so tauri-action's existing-release
PATCH (verified in its create-release.ts) stays idempotent instead of
clobbering the notes. `scripts/bump-version.mjs` and the old tag-triggered
`release.yml` deleted — one versioning system, not two. Commits are
Conventional Commits from now on (AGENTS.md + README).

**Mock-run bugs found and fixed (why running the app matters).** 1. WebView2
`0x8007139F`: the installed 0.1.0 app was running and holds the same WebView2
data folder — closed with the user's approval, mock started. 2. `failed to
initialize plugin updater: invalid type: null, expected struct Config`: the
plugin requires a `plugins.updater` object in tauri.conf.json and `pubkey` is
a required field (confirmed in the crate's config.rs) — fixed by moving the
pubkey + installMode into the config and dropping the redundant const from
`updater.rs`.

**Verification (2026-12-18).** `cargo fmt --check`, `cargo clippy --all-targets
-- -D warnings`, `cargo test` (200 passed), `pnpm build` (95.40 kB JS + 9.53 kB
CSS gzipped) and `cargo check --target aarch64-linux-android` all green. Mock
app run and captured over the WebView2 debug port (shots/, gitignored): the
overlay renders LVL · K/D · HS · PEAK with per-player peak badges and rank
badges beside the names (casual queue; ranked swaps LVL for RR), missing data
stays a muted dash; Settings shows the new Updates card. The overlay capture
forced the fade-in class through a one-off devtools evaluate — screenshot-only,
no code change; the hold-to-look gate is untouched.

**Bootstrap caveats.** The published 0.1.0 has no updater code and no
`latest.json`: the first updater-capable release must be installed manually
once. The build job needs the `TAURI_SIGNING_PRIVATE_KEY` repo secret (content
of `~/.tauri/valoradar.key`) before the first release PR is merged. The repo
must stay public for the unauthenticated manifest fetch.

**Files.** `src-tauri/src/updater.rs` (new), `src-tauri/src/{lib,commands,endpoints,error,modes,shared}.rs`,
`src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`,
`src/lib/{types,api,store}.ts`, `src/overlay/Overlay.tsx`,
`src/dashboard/{Dashboard,SettingsPanel,updates}.tsx` (updates.tsx new),
`src/styles.css`, `release-please-config.json` (new),
`.release-please-manifest.json` (new), `CHANGELOG.md` (new),
`.github/workflows/release-please.yml` (new, replaces release.yml),
`scripts/bump-version.mjs` (deleted), `README.md`, `AGENTS.md`, `WORKLOG.md`.

**Chunk 12 addendum — first release-please run (2026-12-19).** The first
workflow run failed twice before the release PR appeared; root causes, found
by temporarily posting CLI output as repo issues (anonymous API cannot read
Actions logs): (1) the repo setting "Allow GitHub Actions to create and
approve pull requests" was disabled — 403 on PR creation, flipped by the user
in Settings -> Actions; (2) `issues: write` was missing from the workflow
permissions (explicit maps set unlisted scopes to none) and
`bump-minor-pre-major: true` was added so `feat` on 0.x proposes a minor bump.
Release PR #2 (0.1.0 -> 0.2.0) then opened with exactly the right files:
Cargo.toml, Cargo.lock, tauri.conf.json (GenericJson extra-file), manifest and
the root CHANGELOG.md. The merge built tag v0.2.0 + release, but the build
job failed: a debug job proved `TAURI_SIGNING_PRIVATE_KEY` arrived empty in
CI (secret missing/misnamed/wrong tab). Workflow hardened in response: a
pre-flight step fails with a readable `::error::` annotation when the secret
is empty, and `workflow_dispatch` accepts a tag input to re-build an existing
release (notes read back via API so they are not clobbered) — the recovery
path for v0.2.0 without deleting the tag.

---

## 2026-12-19 · Chunk 13 — Store broken: Riot removed the v2 storefront and prices endpoints

**Report.** The Store tab on the production app (0.2.0) showed "Store
unavailable". Investigation, non-invasive first: the game client was running,
the lockfile candidates exist, `players.json` showed fresh MMR/match data
(pd works), no `store.json` cache had ever been written (every fetch failed
before the cache write), and `git diff 8c01e16..HEAD` proved **no code on the
store's request path changed in this session** (store.rs, http.rs, wire.rs,
auth.rs byte-identical to 0.1.0; endpoints.rs only gained UPDATE_MANIFEST).

**Root cause (live probe).** A new read-only diagnostic,
`src-tauri/examples/storeprobe.rs`, replays the app's own request path with
the crate's modules and prints status codes/shapes only — never tokens.
Against the live API: `GET /store/v2/storefront/{puuid}` → **404**,
`GET /store/v1/prices` → **404**, `POST /store/v3/storefront/{puuid}` with an
empty JSON body → **200**, entitlements → 200, MMR control → 200. Corroborated
by an actively maintained community project (exoflex6/Storefront, pushed
2026-11) that migrated to the same v3 POST. Riot deprecated the v2 storefront
GET and the prices list; v3 carries offer costs inline.

**Fix.**
- `endpoints::path::storefront` → `/store/v3/storefront/{puuid}`; the dead
  `PRICES` const removed.
- `store::load` fetches the storefront with `pd_post` and an empty JSON body
  (through `wire`, exact-case headers preserved); the prices request is
  dropped — two requests per rotation now (storefront POST + entitlements
  GET). Budget tables in README/AGENTS updated.
- `parse_entitlements` reads the v3 grouped shape
  (`EntitlementsByTypes[].Entitlements[].ItemID`) plus the legacy flat array —
  without this, ownership marks would all render false.
- `parse_bundle` prefers the v3 authoritative totals
  (`TotalDiscountedCost`/`TotalBaseCost`/`TotalDiscountPercent`), falls back
  to summing per-item prices, and accepts `FeaturedBundle.Bundles[]` when the
  singular `Bundle` is absent.
- `parse_daily` / `parse_night_market` needed no changes — the live v3 shape
  keeps `SkinsPanelLayout.SingleItemStoreOffers[].{OfferID,Cost}` and
  `BonusStoreOffers[].{Offer,DiscountCosts,DiscountPercent}` (verified live;
  the Night Market was open with 6 offers during testing).
- `resolve` drops the price-list fallback; a missing inline cost renders the
  muted dash per the UI contract.
- Tests: 205 passing (+5), including v3-shaped fixtures for daily offers,
  night market, grouped entitlements, bundle totals and the `Bundles[]`
  fallback, plus malformed-input cases. The probe stays in the repo as a
  diagnostic (`cargo run --example storeprobe`, documented in AGENTS.md).
- Also fixed a pre-existing README corruption (a literal BEL byte where
  `\app` should be in the store.json path).

**Verification.** `cargo fmt --check`, `clippy -D warnings`, 205 tests,
`pnpm build` all green; the probe re-run confirms the exact call `load()` now
makes returns 200 with 4 daily offers, the featured bundle (8 items) and the
Night Market. Released as 0.2.1 through the release-please flow; installed
0.2.0 apps receive it through the new auto-updater.

**Not done.** The v3 payload adds sections the app does not render yet
(`AccessoryStore`, `UpgradeCurrencyStore`, `PluginStores`) — future enhancement,
not required to fix the breakage.

**Files.** `src-tauri/src/endpoints.rs`, `src-tauri/src/store.rs`,
`src-tauri/examples/storeprobe.rs` (new), `README.md`, `AGENTS.md`,
`WORKLOG.md`.

## 2026-12-19 · Chunk 14 — Update prompt dialog with rendered markdown notes

**Request.** Replace the slim update banner with a modal dialog that opens on
launch (when a newer signed build exists) and when the settings check finds
one: "A new update is available", with the release notes rendered as markdown.

**What changed.**
- `src/lib/markdown.tsx` (new): a small dependency-free markdown renderer that
  produces React elements only — never HTML strings — so remote note content
  cannot inject markup. Supports the release-please subset: headings (h1-h4),
  paragraphs, bullet/ordered lists, bold, italic, inline code, links and
  horizontal rules. Links are reported through an `onLink` callback instead of
  navigating the webview. Bundle cost: +1.35 kB gzip JS, +0.38 kB CSS.
- `updater::open_release_link` (new command): opens a note link in the system
  browser via the opener plugin (all platforms). The notes are remote
  markdown, so the URL must parse, be https, and match
  `endpoints::RELEASE_NOTES_HOST` (`github.com`) exactly — subdomains,
  lookalike hosts, http and `javascript:` are refused. Unit tests cover the
  allowlist (207 tests passing, +2).
- `UpdateDialog` (`src/dashboard/updates.tsx`): modal in the card chamfer
  language (outer frame layer + 1px-inner fill, flat dim backdrop, no blur).
  Header carries the brand mark, the title and `current → new` versions; the
  notes area scrolls; download progress and the staged/restart state render
  inside the dialog; footer has Later + Install update (Escape and backdrop
  click dismiss).
- `Dashboard.tsx`: the dialog opens once per version from one effect on the
  update store — the launch probe and the manual check share the store, so
  both paths are covered. Dismissing keeps it closed until the next launch;
  the settings card gains a "View update" button to reopen it. The old
  `UpdateBanner` strip and its CSS are removed; the card no longer dumps raw
  markdown.
- Mock demo: `VALORADAR_MOCK_UPDATE=1 pnpm mock` makes `mock_status` report a
  fake 9.9.9 update with sample markdown notes (headings, bold, lists, links,
  inline code, hr) so the dialog can be reviewed offline via Settings →
  Updates → Check for updates.

**Verification.** `cargo fmt --check`, `clippy -D warnings`, 207 tests and
`pnpm build` all green; bundle 96.75 kB JS + 9.91 kB CSS gzip (budget 200 kB).

**Files.** `src/lib/markdown.tsx` (new), `src/lib/api.ts`,
`src/dashboard/updates.tsx`, `src/dashboard/Dashboard.tsx`, `src/styles.css`,
`src-tauri/src/updater.rs`, `src-tauri/src/commands.rs`,
`src-tauri/src/endpoints.rs`, `src-tauri/src/lib.rs`, `WORKLOG.md`.

## 2026-12-19 · Chunk 15 — Rank in the Current match tab, match filters, history beyond ten

**Request.** Show the rank in the "Current match" tab, add filters for my
matches, and load more than the previous ten.

**What changed.**
- *Rank in Current match.* The rank badge now rides beside the Riot ID in
  **every** mode (`LiveRow`, dashboard), mirroring the overlay and the client:
  a tier is a property of the player, not of the queue. Rank data was already
  fetched for every roster player in every mode (`/mmr/v1/players/{puuid}`,
  once per generation, disk-cached) — only the rendering was gated on ranked
  queues. The ranked column keeps the RR number (header "Rank · RR" → "RR");
  non-ranked modes keep the account-level cell. No badge is duplicated and a
  missing tier still renders the muted dash.
- *More than ten matches.* `profile::HISTORY_LEN` 10 → 30 and
  `RR_HISTORY_LEN` 20 → 30 so per-match RR deltas cover the loaded rows and
  the RR graph gains points. Match details are read through the on-disk match
  store, so a refresh only pays for matches played since the last one; the
  first refresh after this change pays once per older match, then never again.
- *Match filters.* New `MatchFilter` + `filterMatches` + `MatchFilters`
  (`src/dashboard/panels.tsx`): result (all/wins/losses), mode, map and agent
  facets, derived in memory from the loaded rows — no extra requests. Options
  are the distinct display labels of the loaded history (map labels resolve
  through `gamedata` exactly like the table); a chosen value stays selectable
  even when a refresh drops it. The bar sits above the summary and applies to
  the summary and the match list (count readout "N of M", Reset link, empty
  state when nothing fits); the side roll-ups stay full-history aggregates.
- *Mock.* The fake profile history grew from 8 to 14 rows across the mode
  families so the filters and the beyond-ten list can be exercised offline
  (`pnpm mock`); the row-set test updated to match.

**Verification.** `cargo fmt --check`, `clippy -D warnings`, 207 tests and
`pnpm build` all green; bundle 97.34 kB JS + 10.07 kB CSS gzip (+0.75 kB,
budget 200 kB).

**Files.** `src-tauri/src/profile.rs`, `src-tauri/src/mock.rs`,
`src/dashboard/panels.tsx`, `src/dashboard/Dashboard.tsx`, `src/styles.css`,
`WORKLOG.md`.

## 2026-12-19 · Chunk 16 — Hotfix: match history blank after 0.4.0 (Riot caps endIndex at 20)

**Incident.** After updating to 0.4.0 the dashboard loaded identity, rank and
RR but everything match-derived was empty: 0 matches, K/D/HS%/WR dashes, no
agent/map/weapon roll-ups, no icons that come from match rows. Player
profiles opened from the live roster rendered text but the user reported
missing icons.

**Diagnosis (live, read-only).** The backend was healthy — match details and
player stats were being cached on disk — so the break was in one fetch. A new
read-only probe (`src-tauri/examples/historyprobe.rs`, same pattern as
`storeprobe`; status codes and id counts only, never tokens) replayed the
history request against the running client:

- `endIndex=10` → 200, 10 ids
- `endIndex=20` → 200, 20 ids
- `endIndex=30` → **HTTP 400**

Chunk 15 raised `HISTORY_LEN` from 10 to 30; Riot refuses `endIndex` above 20
on `/match-history/v1/history/{puuid}`, the request failed, and the graceful
degradation turned that into "no matches" everywhere. `competitiveupdates`
tolerates `size=30`, which is why the RR graph kept working.

**Fix.**
- `profile::HISTORY_LEN` 30 → **20** (the verified maximum) and
  `RR_HISTORY_LEN` back to 20 so RR deltas cover every loaded row.
- New `fetch_history` helper + one retry at `HISTORY_FALLBACK_LEN` (10) when
  the wide request is refused, so a future Riot cap change degrades to fewer
  rows instead of none. All other callers were already under the cap
  (`players::MATCHES` 10, `state::RECENT_LEN` 5).
- The cap is documented on `endpoints::path::match_history` and on the
  constant; `historyprobe` stays in the repo as a diagnostic (AGENTS.md).
- Player-profile icons: reproduced by clicking through two roster players
  under CDP in a fresh 0.4.0 session — both profiles loaded with every image
  OK (22/22), so that path is healthy; the user's session had additionally
  been updated underneath itself (the NSIS installer ran while the app was
  open), which can leave a running session serving stale state. Re-check
  after the 0.4.1 restart; the report stays open if it reproduces.

**Verification.** `cargo fmt --check`, `clippy -D warnings`, 207 tests green;
the probe re-run confirms 20 answers and 30 refuses. Frontend untouched.

**Files.** `src-tauri/src/profile.rs`, `src-tauri/src/endpoints.rs`,
`src-tauri/examples/historyprobe.rs` (new), `AGENTS.md`, `WORKLOG.md`.

## 2026-12-19 · Chunk 17 — Stranger profiles show their player card instead of a letter

**Report.** Clicking a player from the Current match roster opened a profile
whose avatar was the name-initial letter instead of the player's card art.

**Diagnosis.** `players::fetch` (the by-puuid pipeline every roster click
uses) only filled `profile.card`/`card_wide` for the local player — the
loadout endpoint answers for nobody else — and the code comment claimed "a
stranger's page shows the agent art", which the hero never implemented: an
empty card renders the letter fallback. A CDP audit of a live stranger
profile confirmed it (hero text began with the initial; every *image* on the
page loaded, which is why image-only audits missed it).

**Fix.** The raw match-details payload carries `playerCard` per player
(`players[].subject`/`playerCard`, the same shape `matches.rs` already
parses), and `players::fetch` already downloads the stranger's recent
matches. New `match_card` helper extracts the requested player's card id
from those payloads (newest match with a real one wins); for non-self
profiles the card is resolved through `assets.card` into `card`/`card_wide`.
Self keeps the loadout path. A stranger with no matches keeps the letter
fallback. Unit test covers the extraction (right player only, missing
array, wrong shape, empty card).

**Verification.** `cargo fmt --check`, `clippy -D warnings`, 208 tests green;
live click-through under CDP on the dev build confirms the avatar renders
the stranger's card art.

**Files.** `src-tauri/src/players.rs`, `WORKLOG.md`.

## 2026-12-20 · Chunk 18 — The filters see the whole match history, not 20 rows

**Request.** "Is it possible to have every single match, for the filtering
system, and not only 20?"

**Answer, verified live.** Yes. The 20 cap is on the request *window*, not the
history depth: `historyprobe` (extended) showed `startIndex=20&endIndex=40`
and `40..60` both answer 20 ids while `0..100` is refused (HTTP 400), and a
page walk counted the account's full history (94 matches at the time).
`competitiveupdates` tolerates `size=100`.

**What changed.**
- `endpoints::path::match_history_page(puuid, start, end)` (new;
  `match_history` now delegates to it) + endpoint test.
- `profile.rs`: the single history request became `walk_history` — pages of
  20, newest first, until a partial/empty page, a mid-walk failure (keeps
  what was collected), or the 50-page safety bound (1000 matches). A refused
  first page restarts the walk once at page size 10, so a future Riot cap
  change degrades instead of blanking. `RR_HISTORY_LEN` 20 → 100 so ranked
  rows keep their RR deltas across the whole history.
- Cost: one page request per 20 matches per refresh (5 for this account) +
  one detail request per match not yet in the on-disk store — the store
  already held ~94 files (1.2 MB), so the first full load is mostly cache
  hits and steady state is unchanged.
- Dashboard: long histories render in slices of 100 with a "Show all N
  matches" toggle; the summary and the filters always see the full set.

**Verification.** `cargo fmt --check`, `clippy -D warnings`, 208 tests,
`pnpm build` green; the paging itself was verified live with historyprobe
before implementing. The in-app result (row count, filters over the full
set) is to be confirmed on the released build.

**Files.** `src-tauri/src/profile.rs`, `src-tauri/src/endpoints.rs`,
`src-tauri/examples/historyprobe.rs`, `src/dashboard/Dashboard.tsx`,
`src/styles.css`, `WORKLOG.md`.

## 2026-12-20 · Chunk 19 — Roll-ups follow the filters; overview cards aligned

**Requests.** (1) "Update the top maps, weapons kills and agents based on the
filter selected." (2) "Align the cards on the dashboard so it doesn't look
messy" (screenshot of the overview tab with ragged card bottoms).

**Filter-following roll-ups.** The matches-tab side cards were full-history
aggregates while the summary and table filtered. They now derive from the same
filtered rows:
- `AgentRoll` takes its local pass (no Rust `agents` prop on that tab); its
  HS% average now skips rows without shot data instead of counting dashes as
  zero.
- `MapRoll` gets `rollMaps(filteredMatches, gameData)`.
- `WeaponRoll` gets a new `rollWeapons(filteredMatches, gameData)`. Weapons
  were the hard part: `MatchRow` carried no weapon data, so per-match kills
  (weapon uuid → kills) now ride from the stored `MatchRecord.weapons` onto
  each row (`profile.rs` builds rows from records), weapon ids resolve through
  `gamedata` like every other id (`GameData.weapons` added on both sides,
  keyed by uuid + name), and the mock rows carry fake kills on real uuids.
  Community-API rows keep empty weapons, as before.
- The overview tab keeps the Rust full-history roll-ups (it is a digest, no
  filters there); stranger pages are unchanged.

**Alignment.** The overview grid used `align-items: start` plus `align-self`
overrides, so each paired card kept its content height and the shorter one
left a ragged gap. Cards now stretch to the row height (grid default), so the
chart/trends, agents/maps and weapons/recent-form pairs share bottom edges.

**Verification.** `cargo fmt --check`, `clippy -D warnings`, 208 tests,
`pnpm build` (tsc) all green. Visual confirmation of the alignment and the
filter-following cards is pending on the released build.

**Files.** `src-tauri/src/gamedata.rs`, `src-tauri/src/shared.rs`,
`src-tauri/src/profile.rs`, `src-tauri/src/mock.rs`,
`src-tauri/src/players.rs`, `src/lib/types.ts`, `src/lib/gamedata.ts`,
`src/dashboard/panels.tsx`, `src/dashboard/Dashboard.tsx`, `src/styles.css`,
`WORKLOG.md`.

## 2026-12-20 · Chunk 20 — Top maps hides when a single map is filtered

**Request.** In the filtering tab, drop the "Top maps" card when a single map
is selected — it would only list the map already picked.

**Change.** The matches-tab side column renders `MapRoll` only while the map
facet is `all`; selecting one map hides the card (agents and weapons stay,
they still aggregate usefully over that map's games). One conditional in
`Dashboard.tsx`; overview tab untouched.

**Verification.** `pnpm build` (tsc) green.

**Files.** `src/dashboard/Dashboard.tsx`, `WORKLOG.md`.

## 2026-12-20 · Chunk 21 — Release tooling: version from the repo root so frontend-only commits release

**Incident.** The top-maps filter commit (frontend-only) never produced a
release PR: release-please ran green on the push but opened nothing, and a
retrigger commit changed nothing. Root cause, confirmed against the
release-please source and the 0.5.0 changelog: the package was configured at
path `src-tauri`, and `CommitSplit` attributes commits to a package by the
files they touch — commits that touch only `src/` (frontend) were invisible
to versioning. The 0.5.0 notes prove it: the styles.css-only alignment fix
(2f8094e) was silently dropped while Rust-touching commits were listed.

**Fix (verified against release-please source).**
- Package moved to the repository root ("."): `manifest.ts` gives the root
  path *all* commits (`path === ROOT_PROJECT_PATH ? commits : splitCommits[path]`).
- Release type `rust` needs `Cargo.toml` at the package path, so the strategy
  becomes `simple` with a new canonical root `VERSION` file (DefaultUpdater
  writes the bare version string — verified in `updaters/default.ts`).
- Version propagation via extra-files: `src-tauri/tauri.conf.json` (json,
  `$.version` — same updater as before) and `src-tauri/Cargo.toml` (string
  form → annotation-based Generic updater; the version line carries
  `# x-release-please-version`, which replaces only the semver on annotated
  lines and preserves formatting — the toml+jsonpath updater would reformat
  the whole file and strip comments, verified in `updaters/generic-toml.ts`).
- `.release-please-manifest.json` key migrated `src-tauri` → `.` (0.5.0).
- Workflow outputs: the action emits unprefixed output names for the root
  path (`setPathOutput` special-cases `.`), so the job mapping changed from
  `src-tauri--release_created`/`src-tauri--tag_name` to
  `release_created`/`tag_name` — without this the installer build would have
  silently stopped running on releases.
- `Cargo.lock` is no longer bumped by release-please; cargo refreshes it on
  the next local build (documented in AGENTS.md).

**Effect.** The pending top-maps feat (52c7f7f) and this ci commit are now
visible to release-please; the next run should open the 0.6.0 PR with the
feat in the notes.

**Files.** `release-please-config.json`, `VERSION` (new),
`.release-please-manifest.json`, `src-tauri/Cargo.toml`,
`.github/workflows/release-please.yml`, `AGENTS.md`, `WORKLOG.md`.
