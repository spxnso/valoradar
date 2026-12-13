import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  getDiagnostics,
  getMeta,
  getSettings,
  refreshProfile,
  setSettings,
} from "../lib/api";
import { riotId } from "../lib/format";
import { profileStore, useProfile, useSnapshot } from "../lib/store";
import type { Diagnostics, Meta, Settings } from "../lib/types";
import { Onboarding } from "./Onboarding";
import {
  AgentRoll,
  EmptyState,
  HeroCard,
  MatchSummary,
  MatchTable,
  RecentForm,
  RrGraph,
  StatusBanner,
  TrendTiles,
} from "./panels";
import { DiagnosticsBar, SettingsPanel } from "./SettingsPanel";

type Tab = "overview" | "matches" | "settings";

const TABS: { id: Tab; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "matches", label: "Matches" },
  { id: "settings", label: "Settings" },
];

/**
 * Main window: own profile, RR graph, match history, settings.
 *
 * Data arrives as events; the only invokes are the initial settings/meta read,
 * a diagnostics read when the snapshot revision changes (IPC only, no network)
 * and explicit user actions.
 */
export function Dashboard() {
  const snapshot = useSnapshot();
  const profile = useProfile();
  const [tab, setTab] = useState<Tab>("overview");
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
    setTab("overview");
  }, [changeSettings]);

  const offline = snapshot.phase === "offline";
  const signedOut = useMemo(() => {
    const note = snapshot.note.toLowerCase();
    return signedOutNote(note);
  }, [snapshot.note]);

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
              className={tab === entry.id ? "tab tab--active" : "tab"}
              onClick={() => setTab(entry.id)}
            >
              {entry.label}
            </button>
          ))}
        </nav>
        <span className="spacer" />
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
        {tab === "overview" ? (
          <div className="overview">
            <HeroCard
              profile={profile}
              name={name}
              region={settings.region}
              fallbackName={snapshot.selfName}
            />
            <TrendTiles profile={profile} />
            <RrGraph profile={profile} />
            <RecentForm matches={profile.matches} onSeeAll={() => setTab("matches")} />
            <section className="card card--wide">
              <div className="card-head">
                <h2 className="card-title">Match history</h2>
                <button className="link" onClick={() => setTab("matches")}>
                  All matches →
                </button>
              </div>
              {profile.matches.length === 0 ? (
                <EmptyState
                  title="No competitive games yet"
                  detail="Play a ranked game and the result shows up here within a second."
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
                    detail="Competitive games appear here with kills, headshots and RR change."
                  />
                ) : (
                  <MatchTable matches={profile.matches} />
                )}
              </section>
              <AgentRoll matches={profile.matches} />
            </div>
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
