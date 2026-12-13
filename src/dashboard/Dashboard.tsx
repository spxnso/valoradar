import { useCallback, useEffect, useState } from "react";
import { Sparkline } from "../components/Sparkline";
import {
  getDiagnostics,
  getMeta,
  getSettings,
  refreshProfile,
  setSettings,
} from "../lib/api";
import { phaseLabel } from "../lib/format";
import { profileStore, useProfile, useSnapshot } from "../lib/store";
import type { Diagnostics, Meta, Settings } from "../lib/types";
import { MatchList, ProfileCard } from "./panels";
import { DiagnosticsBar, SettingsPanel } from "./SettingsPanel";

type Tab = "overview" | "settings";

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

  const changeSettings = useCallback(
    (patch: Partial<Settings>) => {
      setSettingsState((current) => {
        if (!current) return current;
        const next = { ...current, ...patch };
        void setSettings(next)
          .then((saved) => setSettingsState(saved))
          .catch(() => setSettingsState(current));
        return next;
      });
    },
    [],
  );

  return (
    <div className="app">
      <header className="topbar">
        <span className="brand">VALORADAR</span>
        <span className={`phase-chip phase-${snapshot.phase}`}>
          {phaseLabel(snapshot.phase)}
        </span>
        {snapshot.note ? (
          <span className="status-note" title={snapshot.note}>
            {snapshot.note}
          </span>
        ) : null}
        {snapshot.mode === "mock" ? <span className="chip mock">mock</span> : null}
        {meta ? <span className="chip subtle">v{meta.version}</span> : null}
        <span className="spacer" />
        <nav className="tabs">
          <button
            className={tab === "overview" ? "tab active" : "tab"}
            onClick={() => setTab("overview")}
          >
            Overview
          </button>
          <button
            className={tab === "settings" ? "tab active" : "tab"}
            onClick={() => setTab("settings")}
          >
            Settings
          </button>
        </nav>
        <button className="button" onClick={refresh} disabled={busy}>
          {busy ? "Refreshing…" : "Refresh"}
        </button>
      </header>

      <main className="content">
        {tab === "overview" ? (
          <div className="overview">
            <ProfileCard profile={profile} snapshot={snapshot} />
            <div className="overview-main">
              <section className="card graph-card">
                <div className="card-head">
                  <h2 className="card-title">Ranked rating</h2>
                  <span className="card-hint">
                    last {profile.rrHistory.length || 0} games
                  </span>
                </div>
                <Sparkline
                  values={profile.rrHistory.map((point) => point.rr)}
                  color={profile.rankColor}
                />
              </section>
              <MatchList matches={profile.matches} />
            </div>
          </div>
        ) : settings ? (
          <SettingsPanel
            settings={settings}
            meta={meta}
            onChange={changeSettings}
            onRefresh={refresh}
            busy={busy}
          />
        ) : (
          <p className="empty">Loading settings…</p>
        )}
      </main>

      <DiagnosticsBar diagnostics={diagnostics} />
    </div>
  );
}
