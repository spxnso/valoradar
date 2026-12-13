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
import { profileStore, useProfile, useSnapshot } from "../lib/store";
import type { Diagnostics, DirectoryEntry, Meta, Settings } from "../lib/types";
import { Onboarding } from "./Onboarding";
import {
  AgentRoll,
  EmptyState,
  HeroCard,
  LiveRoster,
  MapRoll,
  MatchSummary,
  MatchTable,
  RecentForm,
  rollMaps,
  RrGraph,
  StatusBanner,
  TrendTiles,
} from "./panels";
import { PlayerPage } from "./PlayerPage";
import { PlayerSearch } from "./Search";
import { DiagnosticsBar, SettingsPanel } from "./SettingsPanel";

type Tab = "overview" | "matches" | "live" | "settings";

const TABS: { id: Tab; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "matches", label: "Matches" },
  { id: "live", label: "Current match" },
  { id: "settings", label: "Settings" },
];

/** Which page the main window shows: a tab, or one player's profile. */
type View =
  | { kind: "tabs"; tab: Tab }
  | { kind: "player"; puuid: string; name: string; from: Tab };

/**
 * Screenshot harness: `VITE_MOCK_TAB` / `VITE_MOCK_PLAYER` open a given screen
 * on first paint so a review run does not need synthetic clicks. Both are
 * inlined at build time and are simply absent from a normal build.
 */
function initialView(): View {
  const player = import.meta.env.VITE_MOCK_PLAYER;
  if (player) {
    return { kind: "player", puuid: player, name: "Mock Player", from: "live" };
  }
  const tab = import.meta.env.VITE_MOCK_TAB;
  if (tab === "matches" || tab === "live" || tab === "settings") {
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

  /** Opening a player keeps the tab to return to. */
  const openPlayer = useCallback((puuid: string, name: string, from: Tab) => {
    setView({ kind: "player", puuid, name, from });
  }, []);

  const openEntry = useCallback(
    (entry: DirectoryEntry) => {
      openPlayer(
        entry.puuid,
        riotId(entry.name, entry.tag),
        view.kind === "tabs" ? view.tab : "live",
      );
    },
    [openPlayer, view],
  );

  const openFromRoster = useCallback(
    (puuid: string) => {
      const player = snapshot.roster.find((entry) => entry.puuid === puuid);
      openPlayer(
        puuid,
        player ? riotId(player.name, player.tag) : "Player",
        "live",
      );
    },
    [openPlayer, snapshot.roster],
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

  const offline = snapshot.phase === "offline";
  const signedOut = useMemo(() => signedOutNote(snapshot.note.toLowerCase()), [snapshot.note]);
  const tab = view.kind === "tabs" ? view.tab : null;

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
          {TABS.map((entry) => (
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
        <PlayerSearch onSelect={openEntry} />
        <div className="topbar__status">
          <span className={`phase-chip phase-${snapshot.phase}`}>
            {snapshot.phase === "agent_select"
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
        {offline ? (
          <StatusBanner
            tone="info"
            title="VALORANT is not running"
            detail="Start the game to pick up agent select and live matches. Everything below is the last known data."
          />
        ) : null}
        {signedOut ? (
          <StatusBanner
            tone="warn"
            title="Riot session not available"
            detail={snapshot.note}
          />
        ) : null}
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
            puuid={view.puuid}
            fallbackName={view.name}
            onBack={() => setView({ kind: "tabs", tab: view.from })}
          />
        ) : null}

        {tab === "overview" ? (
          <div className="overview">
            <HeroCard
              profile={profile}
              name={name}
              region={settings.region}
              fallbackName={snapshot.selfName}
              rosterLevel={selfLevel}
            />
            <TrendTiles profile={profile} />
            <RrGraph profile={profile} />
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
                <MatchTable matches={profile.matches.slice(0, 6)} compact />
              )}
            </section>
          </div>
        ) : null}

        {tab === "matches" ? (
          <div className="matches">
            <MatchSummary matches={profile.matches} />
            <div className="matches__grid">
              <section className="card">
                <div className="card-head">
                  <h2 className="card-title">Recent matches</h2>
                  <span className="card-hint">
                    {profile.matches.length} loaded
                  </span>
                </div>
                {profile.matches.length === 0 ? (
                  <EmptyState
                    title="No matches to show"
                    detail="Every mode appears here with kills, headshots and RR where the ladder applies."
                  />
                ) : (
                  <MatchTable matches={profile.matches} />
                )}
              </section>
              <div className="matches__side">
                <AgentRoll matches={profile.matches} />
                <MapRoll maps={mapRoll} />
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
              The in-game overlay stays click-through: hold the scoreboard key in
              game, then open a row here to read that player&apos;s history.
            </p>
          </div>
        ) : null}

        {tab === "settings" ? (
          <SettingsPanel
            settings={settings}
            meta={meta}
            onChange={changeSettings}
            onRefresh={refresh}
            busy={busy}
            diagnostics={diagnostics}
          />
        ) : null}
      </main>

      <DiagnosticsBar diagnostics={diagnostics} />
    </div>
  );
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
