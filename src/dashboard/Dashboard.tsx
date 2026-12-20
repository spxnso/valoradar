import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  getDiagnostics,
  getMeta,
  getSettings,
  refreshProfile,
  setSettings,
} from "../lib/api";
import { riotId } from "../lib/format";
import { useGameData } from "../lib/gamedata";
import {
  checkForUpdate,
  profileStore,
  startUpdateInstall,
  useProfile,
  useSnapshot,
  useUpdate,
} from "../lib/store";
import type { Diagnostics, DirectoryEntry, Meta, Settings } from "../lib/types";
import { ProfileHero, profileHero } from "./hero";
import { MatchPage } from "./MatchPage";
import { Onboarding } from "./Onboarding";
import {
  AgentRoll,
  EmptyState,
  LiveRoster,
  MapRoll,
  MatchFilters,
  MatchSummary,
  MatchTable,
  filterMatches,
  NO_MATCH_FILTER,
  type MatchFilter,
  RecentForm,
  rollMaps,
  rollWeapons,
  RrGraph,
  StatusBanner,
  TrendTiles,
  WeaponRoll,
} from "./panels";
import { PlayerPage, type PlayerTarget } from "./PlayerPage";
import { SignInPanel } from "./SignInPanel";
import { PlayerSearch, type SearchTarget } from "./Search";
import { StorePage } from "./Store";
import { DiagnosticsBar, SettingsPanel } from "./SettingsPanel";
import { UpdateDialog, type UpdateControls } from "./updates";

type Tab = "overview" | "matches" | "live" | "store" | "settings";

/** Rows rendered before the "show all" button appears on long histories. */
const MATCH_RENDER_CAP = 100;

const TABS: { id: Tab; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "matches", label: "Matches" },
  { id: "live", label: "Current match" },
  { id: "store", label: "Store" },
  { id: "settings", label: "Settings" },
];

/**
 * Which page the main window shows: a tab, one player's profile (local or
 * searched), or one finished match.
 */
type View =
  | { kind: "tabs"; tab: Tab }
  | { kind: "player"; target: PlayerTarget; name: string; from: Tab }
  | { kind: "match"; matchId: string; map: string; from: Tab };

/**
 * Screenshot harness: `VITE_MOCK_TAB` / `VITE_MOCK_PLAYER` open a given screen
 * on first paint so a review run does not need synthetic clicks. Both are
 * inlined at build time and are simply absent from a normal build.
 */
function initialView(): View {
  const match = import.meta.env.VITE_MOCK_MATCH;
  if (match) {
    return { kind: "match", matchId: match, map: "", from: "matches" };
  }
  const searched = import.meta.env.VITE_MOCK_SEARCH;
  if (searched) {
    const [name, tag, region] = searched.split("#");
    if (name && tag) {
      return {
        kind: "player",
        target: { kind: "riot-id", region: region || "eu", name, tag },
        name: `${name}#${tag}`,
        from: "matches",
      };
    }
  }
  const player = import.meta.env.VITE_MOCK_PLAYER;
  if (player) {
    return {
      kind: "player",
      target: { kind: "puuid", puuid: player },
      name: "Mock Player",
      from: "live",
    };
  }
  const tab = import.meta.env.VITE_MOCK_TAB;
  if (tab === "matches" || tab === "live" || tab === "store" || tab === "settings") {
    return { kind: "tabs", tab };
  }
  return { kind: "tabs", tab: "overview" };
}

/**
 * Main window: own profile, RR graph, match history, current match and settings.
 *
 * Data arrives as events; the only invokes are the initial settings/meta read,
 * a diagnostics read when the snapshot revision changes (IPC only, no network)
 * and explicit user actions.
 */
export function Dashboard() {
  const snapshot = useSnapshot();
  const profile = useProfile();
  const [view, setView] = useState<View>(initialView);
  const [settings, setSettingsState] = useState<Settings | null>(null);
  const [meta, setMeta] = useState<Meta | null>(null);
  const [diagnostics, setDiagnostics] = useState<Diagnostics | null>(null);
  const [busy, setBusy] = useState(false);
  const update = useUpdate();
  const [updateBusy, setUpdateBusy] = useState(false);
  const [updateError, setUpdateError] = useState("");
  const [updateDialogOpen, setUpdateDialogOpen] = useState(false);
  /** Version the dialog already opened for; resets each launch. */
  const updatePromptedRef = useRef("");

  /** Manual update check; the startup probe already populated the store. */
  const checkUpdateNow = useCallback(() => {
    setUpdateBusy(true);
    setUpdateError("");
    void checkForUpdate()
      .then((status) => {
        if (!status) setUpdateError("Update check failed — try again later.");
      })
      .finally(() => setUpdateBusy(false));
  }, []);

  /** Download + stage; progress and completion arrive as store events. */
  const installUpdateNow = useCallback(() => {
    setUpdateBusy(true);
    setUpdateError("");
    void startUpdateInstall()
      .then((ok) => {
        if (!ok) setUpdateError("The update could not be installed.");
      })
      .finally(() => setUpdateBusy(false));
  }, []);

  const openUpdateDialog = useCallback(() => setUpdateDialogOpen(true), []);
  const closeUpdateDialog = useCallback(() => setUpdateDialogOpen(false), []);

  const updateControls: UpdateControls = useMemo(
    () => ({
      state: update,
      busy: updateBusy,
      error: updateError,
      onCheck: checkUpdateNow,
      onInstall: installUpdateNow,
      onOpenDialog: openUpdateDialog,
    }),
    [update, updateBusy, updateError, checkUpdateNow, installUpdateNow, openUpdateDialog],
  );

  /**
   * Opens the update dialog once per version when a newer build exists. The
   * launch probe and the manual check share the store, so one effect covers
   * both; dismissing keeps it closed until the next launch or "View update".
   */
  useEffect(() => {
    const status = update.status;
    if (!status?.available || !status.version || update.installed) return;
    if (updatePromptedRef.current === status.version) return;
    updatePromptedRef.current = status.version;
    setUpdateDialogOpen(true);
  }, [update.status, update.installed]);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      const [nextSettings, nextMeta] = await Promise.all([getSettings(), getMeta()]);
      if (cancelled) return;
      setSettingsState(nextSettings);
      setMeta(nextMeta);
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (document.hidden) return;
    void getDiagnostics()
      .then(setDiagnostics)
      .catch(() => undefined);
  }, [snapshot.revision, profile.updatedAt]);

  /**
   * Navigating away dismisses an open search popover: a screen should never
   * open with a dropdown floating over it.
   */
  useEffect(() => {
    const active = document.activeElement;
    if (active instanceof HTMLElement) active.blur();
    const content = document.querySelector(".content");
    if (content instanceof HTMLElement) content.scrollTop = 0;
  }, [view]);

  const refresh = useCallback(() => {
    setBusy(true);
    void refreshProfile()
      .then((next) => profileStore.set(next))
      .catch(() => undefined)
      .finally(() => setBusy(false));
  }, []);

  /**
   * Every settings write goes through here: the Rust side validates, persists and
   * returns the stored value, which replaces the optimistic copy.
   *
   * The latest stored value lives in a ref so the save is invoked exactly once
   * per change — React may run a state updater twice (StrictMode), and a side
   * effect inside one fired duplicate writes.
   */
  const latest = useRef<Settings | null>(null);
  useEffect(() => {
    latest.current = settings;
  }, [settings]);

  const changeSettings = useCallback((patch: Partial<Settings>) => {
    const current = latest.current;
    if (!current) return;
    const next = { ...current, ...patch };
    latest.current = next;
    setSettingsState(next);
    void setSettings(next)
      .then((saved) => {
        latest.current = saved;
        setSettingsState(saved);
      })
      .catch(() => setSettingsState(current));
  }, []);

  const finishOnboarding = useCallback(() => {
    changeSettings({ onboarded: true });
    setView({ kind: "tabs", tab: "overview" });
  }, [changeSettings]);

  const currentTab: Tab = view.kind === "tabs" ? view.tab : view.from;

  /** Opening a player keeps the tab to return to. */
  const openPlayer = useCallback((target: PlayerTarget, name: string, from: Tab) => {
    setView({ kind: "player", target, name, from });
  }, []);

  const openEntry = useCallback(
    (entry: DirectoryEntry) => {
      openPlayer(
        { kind: "puuid", puuid: entry.puuid },
        riotId(entry.name, entry.tag),
        currentTab,
      );
    },
    [openPlayer, currentTab],
  );

  const openTarget = useCallback(
    (target: SearchTarget) => {
      if (target.kind === "puuid") {
        const known = snapshot.roster.find((entry) => entry.puuid === target.puuid);
        openPlayer(target, known ? riotId(known.name, known.tag) : "Player", currentTab);
      } else {
        openPlayer(target, riotId(target.name, target.tag), currentTab);
      }
    },
    [openPlayer, snapshot.roster, currentTab],
  );

  const openMatch = useCallback(
    (matchId: string, map = "") => {
      setView({ kind: "match", matchId, map, from: currentTab });
    },
    [currentTab],
  );

  const openPlayerByPuuid = useCallback(
    (puuid: string) => {
      const known = snapshot.roster.find((entry) => entry.puuid === puuid);
      openPlayer({ kind: "puuid", puuid }, known ? riotId(known.name, known.tag) : "Player", currentTab);
    },
    [openPlayer, snapshot.roster, currentTab],
  );

  const openFromRoster = useCallback(
    (puuid: string) => {
      openPlayerByPuuid(puuid);
    },
    [openPlayerByPuuid],
  );

  const gameData = useGameData();
  // `/mmr` stopped carrying `AccountLevel`; the lobby payload still has it.
  const selfLevel = useMemo(() => {
    const self = snapshot.roster.find((player) => player.isSelf);
    return self && self.level ? self.level : null;
  }, [snapshot.roster]);
  const mapRoll = useMemo(
    () => rollMaps(profile.matches, gameData),
    [profile.matches, gameData],
  );
  // Matches-tab facets: derived in memory from the loaded rows.
  const [matchFilter, setMatchFilter] = useState<MatchFilter>(NO_MATCH_FILTER);
  const filteredMatches = useMemo(
    () => filterMatches(profile.matches, matchFilter, gameData),
    [profile.matches, matchFilter, gameData],
  );
  // Long histories render in slices so the tab stays snappy; the summary and
  // the filters always see the full set.
  const [showAllMatches, setShowAllMatches] = useState(false);
  const visibleMatches = showAllMatches
    ? filteredMatches
    : filteredMatches.slice(0, MATCH_RENDER_CAP);
  // The side cards follow the filter too: rolled up from the same filtered
  // rows, so every number on the tab agrees with the list below it.
  const filteredMapRoll = useMemo(
    () => rollMaps(filteredMatches, gameData),
    [filteredMatches, gameData],
  );
  const filteredWeapons = useMemo(
    () => rollWeapons(filteredMatches, gameData),
    [filteredMatches, gameData],
  );
  // `openEntry` is what the directory rows fall back to when a search result has
  // no Riot ID; retained so a row always opens *something*.
  void openEntry;

  const offline = snapshot.phase === "offline";
  const signedOut = useMemo(() => signedOutNote(snapshot.note.toLowerCase()), [snapshot.note]);
  // The RSO build (Android) has no local client and no overlay: its signed-out
  // state is the SignInPanel, not the desktop banners.
  const rsoAuth = meta?.authMethod === "rso";
  const tab = view.kind === "tabs" ? view.tab : null;
  // The current-match page only exists while a lobby does. Hiding the tab in the
  // menu (and once the match is over) keeps yesterday's roster off the screen:
  // stale scoreboards are worse than no page at all.
  const liveAvailable = snapshot.phase === "agent_select" || snapshot.phase === "in_match";
  const visibleTabs = liveAvailable ? TABS : TABS.filter((entry) => entry.id !== "live");

  /**
   * Leaving agent select or a match closes the live page: the roster it was
   * rendering belongs to a game that no longer exists.
   */
  useEffect(() => {
    if (view.kind === "tabs" && view.tab === "live" && !liveAvailable) {
      setView({ kind: "tabs", tab: "overview" });
    }
  }, [view, liveAvailable]);

  if (!settings) {
    return (
      <div className="app app--loading">
        <span className="skeleton skeleton--title" />
        <span className="skeleton skeleton--block" />
      </div>
    );
  }

  if (!settings.onboarded) {
    return (
      <Onboarding
        settings={settings}
        meta={meta}
        onChange={changeSettings}
        onFinish={finishOnboarding}
      />
    );
  }

  const hasProfile = Boolean(profile.puuid);
  const name = hasProfile
    ? riotId(profile.name, profile.tag)
    : snapshot.selfName || "Not signed in";

  return (
    <div className="app">
      <header className="topbar">
        <span className="brand">
          <span className="brand__mark" />
          VALORADAR
        </span>
        <nav className="tabs" aria-label="Sections">
          {visibleTabs.map((entry) => (
            <button
              key={entry.id}
              className={
                tab === entry.id
                  ? "tab tab--active"
                  : entry.id === "live" && snapshot.roster.length > 0
                    ? "tab tab--live"
                    : "tab"
              }
              onClick={() => setView({ kind: "tabs", tab: entry.id })}
            >
              {entry.label}
              {entry.id === "live" && snapshot.roster.length > 0 ? (
                <span className="tab__dot" aria-hidden="true" />
              ) : null}
            </button>
          ))}
        </nav>
        <span className="spacer" />
        {settings && meta ? (
          <PlayerSearch
            onSelect={openTarget}
            region={settings.region}
            onRegionChange={(next) => changeSettings({ region: next })}
            regions={meta.regions}
            configured={meta.henrikConfigured}
            onOpenSettings={() => setView({ kind: "tabs", tab: "settings" })}
          />
        ) : null}
        <div className="topbar__status">
          <span className={`phase-chip phase-${snapshot.phase}`}>
            {rsoAuth && !snapshot.selfPuuid
              ? "Signed out"
              : snapshot.phase === "agent_select"
                ? "Agent select"
                : snapshot.phase === "in_match"
                  ? "In match"
                  : snapshot.phase === "menu"
                    ? "In menu"
                    : "Offline"}
          </span>
          {snapshot.mode === "mock" ? <span className="chip">Mock</span> : null}
        </div>
        <button
          className="button"
          onClick={refresh}
          disabled={busy}
          title="Re-read your profile from Riot"
        >
          {busy ? "Syncing…" : "Refresh"}
        </button>
      </header>

      <div className="banners">
        {offline && !rsoAuth ? (
          <StatusBanner
            tone="info"
            title="VALORANT is not running"
            detail="Start the game to pick up agent select and live matches. Everything below is the last known data."
          />
        ) : null}
        {signedOut && !rsoAuth ? (
          <StatusBanner
            tone="warn"
            title="Riot session not available"
            detail={snapshot.note}
          />
        ) : null}
        <SignInPanel meta={meta} onMeta={setMeta} />
        {profile.error ? (
          <StatusBanner
            tone="warn"
            title="Profile refresh failed"
            detail={`${profile.error} — the last successful data is kept.`}
          />
        ) : null}
      </div>

      <main className="content">
        {view.kind === "player" ? (
          <PlayerPage
            target={view.target}
            fallbackName={view.name}
            onBack={() => setView({ kind: "tabs", tab: backTo(view.from, liveAvailable) })}
            onOpenMatch={(matchId) => openMatch(matchId)}
            region={settings.region}
            regions={meta?.regions ?? []}
            onRegionChange={(next) => {
              changeSettings({ region: next });
              if (view.target.kind === "riot-id") {
                setView({ ...view, target: { ...view.target, region: next } });
              }
            }}
            onOpenSettings={() => setView({ kind: "tabs", tab: "settings" })}
          />
        ) : null}

        {view.kind === "match" ? (
          <MatchPage
            matchId={view.matchId}
            fallbackMap={view.map}
            onBack={() => setView({ kind: "tabs", tab: backTo(view.from, liveAvailable) })}
            onOpenPlayer={openPlayerByPuuid}
          />
        ) : null}

        {tab === "overview" ? (
          <div className="overview">
            <ProfileHero
              model={profileHero(profile, name, settings.region, selfLevel)}
            />
            <TrendTiles profile={profile} />
            <RrGraph profile={profile} />
            <AgentRoll matches={profile.matches} agents={profile.agents} />
            <MapRoll maps={mapRoll} title="Top maps" />
            <WeaponRoll weapons={profile.weapons} />
            <RecentForm
              matches={profile.matches}
              onSeeAll={() => setView({ kind: "tabs", tab: "matches" })}
            />
            <section className="card card--wide">
              <div className="card-head">
                <h2 className="card-title">Match history</h2>
                <button
                  className="link"
                  onClick={() => setView({ kind: "tabs", tab: "matches" })}
                >
                  All matches →
                </button>
              </div>
              {profile.matches.length === 0 ? (
                <EmptyState
                  title="No games yet"
                  detail="Play any mode and the result shows up here within a second."
                />
              ) : (
                <MatchTable
                  matches={profile.matches.slice(0, 6)}
                  compact
                  onOpen={(matchId) => openMatch(matchId)}
                />
              )}
            </section>
          </div>
        ) : null}

        {tab === "matches" ? (
          <div className="matches">
            <MatchFilters
              matches={profile.matches}
              filter={matchFilter}
              shown={filteredMatches.length}
              onChange={setMatchFilter}
            />
            <MatchSummary matches={filteredMatches} />
            <div className="matches__grid">
              <section className="card">
                <div className="card-head">
                  <h2 className="card-title">Recent matches</h2>
                  <span className="card-hint">
                    {filteredMatches.length} of {profile.matches.length} loaded · click a
                    row for the scoreboard
                  </span>
                </div>
                {profile.matches.length === 0 ? (
                  <EmptyState
                    title="No matches to show"
                    detail="Every mode appears here with kills, headshots and RR where the ladder applies."
                  />
                ) : filteredMatches.length === 0 ? (
                  <EmptyState
                    title="No matches fit these filters"
                    detail="Reset the filters to see the loaded history again."
                  />
                ) : (
                  <>
                    <MatchTable
                      matches={visibleMatches}
                      onOpen={(matchId) => openMatch(matchId)}
                    />
                    {filteredMatches.length > MATCH_RENDER_CAP ? (
                      <button
                        className="link matches__more"
                        onClick={() => setShowAllMatches((value) => !value)}
                      >
                        {showAllMatches
                          ? "Show less"
                          : `Show all ${filteredMatches.length} matches`}
                      </button>
                    ) : null}
                  </>
                )}
              </section>
              <div className="matches__side">
                <AgentRoll matches={filteredMatches} />
                {/* A single-map filter makes the maps roll-up redundant: it
                    would list the one map you already picked. */}
                {matchFilter.map === "all" ? (
                  <MapRoll maps={filteredMapRoll} title="Top maps" />
                ) : null}
                <WeaponRoll weapons={filteredWeapons} />
              </div>
            </div>
          </div>
        ) : null}

        {tab === "live" ? (
          <div className="live-page">
            <section className="card live-card">
              <LiveRoster
                players={snapshot.roster}
                mode={snapshot.gameMode}
                fetching={snapshot.fetching}
                inGame={
                  snapshot.phase === "agent_select" || snapshot.phase === "in_match"
                }
                onSelect={openFromRoster}
              />
            </section>
            <p className="live-page__hint">
              {rsoAuth
                ? "Live roster from your Riot session. Open a row to read that player's history."
                : "The in-game overlay stays click-through: hold the scoreboard key in game, then open a row here to read that player's history."}
            </p>
          </div>
        ) : null}

        {tab === "store" ? (
          <StorePage onOpenSettings={() => setView({ kind: "tabs", tab: "settings" })} />
        ) : null}

        {tab === "settings" ? (
          <SettingsPanel
            settings={settings}
            meta={meta}
            onChange={changeSettings}
            onRefresh={refresh}
            busy={busy}
            diagnostics={diagnostics}
            onMeta={setMeta}
            updates={updateControls}
          />
        ) : null}
      </main>

      <DiagnosticsBar diagnostics={diagnostics} />
      <UpdateDialog
        controls={updateControls}
        open={updateDialogOpen}
        onClose={closeUpdateDialog}
      />
    </div>
  );
}

/**
 * Where a sub-page returns to. `current match` stops existing the moment the
 * game ends, so a profile opened from it falls back to the overview instead of
 * a tab that is no longer rendered.
 */
function backTo(from: Tab, liveAvailable: boolean): Tab {
  return from === "live" && !liveAvailable ? "overview" : from;
}

/**
 * Notes that mean the local Riot session is gone, not a transient failure.
 * The Rust side emits `credentials unavailable (no-session)` while the player
 * has not signed in, so match the error kind rather than the bare word.
 */
function signedOutNote(note: string): boolean {
  if (!note) return false;
  return (
    note.includes("credentials unavailable") ||
    note.includes("no-session") ||
    note.includes("401") ||
    note.includes("session expired") ||
    note.includes("not signed in")
  );
}
