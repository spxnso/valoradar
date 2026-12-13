import { memo, useCallback, useEffect, useState } from "react";
import { hotkeyLabel, hotkeyName } from "../lib/hotkey";
import type { Diagnostics, Meta, Settings } from "../lib/types";

/** Mirrors `overlay_ui::DEFAULT_TOP` / `DEFAULT_RIGHT` in Rust. */
const DEFAULT_TOP = 348;
const DEFAULT_RIGHT = 16;

interface SettingsPanelProps {
  settings: Settings;
  meta: Meta | null;
  onChange: (patch: Partial<Settings>) => void;
  onRefresh: () => void;
  busy: boolean;
  diagnostics: Diagnostics | null;
}

const POLL_FIELDS: { key: keyof Settings; label: string; hint: string }[] = [
  { key: "pollMenuMs", label: "Menu poll (ms)", hint: "only a state probe runs" },
  {
    key: "pollAgentSelectMs",
    label: "Agent select poll (ms)",
    hint: "how fast locked agents appear",
  },
  {
    key: "pollMatchMs",
    label: "Match poll (ms)",
    hint: "state only, stats are cached",
  },
];

/** Settings: region, overlay behaviour, scoreboard key and poll intervals. */
export const SettingsPanel = memo(function SettingsPanel({
  settings,
  meta,
  onChange,
  onRefresh,
  busy,
  diagnostics,
}: SettingsPanelProps) {
  const [capturing, setCapturing] = useState(false);

  // Rebinding grabs one physical key from the dashboard only; nothing is
  // registered system-wide and nothing is ever sent to the game.
  useEffect(() => {
    if (!capturing) return;
    const onKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.code === "Escape") {
        setCapturing(false);
        return;
      }
      const name = hotkeyName(event.code);
      if (!name) return;
      setCapturing(false);
      onChange({ overlayHotkey: name });
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [capturing, onChange]);

  const startCapture = useCallback(() => setCapturing(true), []);

  return (
    <div className="settings">
      <div className="settings__col">
        <section className="card settings__section">
          <h2 className="card-title">Account</h2>
          <label className="field field--select">
            <span className="field-label">Region</span>
            <select
              value={settings.region}
              onChange={(event) => onChange({ region: event.target.value })}
            >
              {(meta?.regions ?? []).map((region) => (
                <option key={region.id} value={region.id}>
                  {region.label} ({region.id})
                </option>
              ))}
            </select>
            <span className="field-hint">
              Changing region re-authenticates and re-probes the game state.
            </span>
          </label>
          <div className="settings__actions">
            <button className="button" onClick={onRefresh} disabled={busy}>
              {busy ? "Syncing…" : "Refresh profile now"}
            </button>
            <span className="field-hint">
              Re-reads your rank, RR and match history from Riot.
            </span>
          </div>
          <div className="settings__actions">
            <button
              type="button"
              className="button ghost"
              onClick={() => onChange({ onboarded: false })}
            >
              Replay setup
            </button>
            <span className="field-hint">
              Walk through region, key and placement again.
            </span>
          </div>
        </section>

        <section className="card settings__section">
          <h2 className="card-title">Performance</h2>
          <div className="settings__polls">
            {POLL_FIELDS.map((field) => (
              <label key={field.key} className="field">
                <span className="field-label">{field.label}</span>
                <input
                  type="number"
                  min={2000}
                  max={60000}
                  step={500}
                  value={settings[field.key] as number}
                  onChange={(event) =>
                    onChange({
                      [field.key]: Number(event.target.value),
                    } as Partial<Settings>)
                  }
                />
                <span className="field-hint">{field.hint}</span>
              </label>
            ))}
          </div>
          <label className="switch">
            <input
              type="checkbox"
              checked={settings.deepStats}
              onChange={(event) => onChange({ deepStats: event.target.checked })}
            />
            <span>
              Fetch K/D and headshot stats
              <span className="switch__hint">
                Up to five requests per unknown player, cached on disk. Turn it off
                for rank-only, minimal network use.
              </span>
            </span>
          </label>
        </section>

        <section className="card settings__section settings__about">
          <h2 className="card-title">About</h2>
          <p className="settings__copy">
            Valoradar is an unofficial, read-only companion. It talks to Riot&apos;s
            local client API, never to game memory, and never sends input.
          </p>
          <p className="settings__copy">
            Not affiliated with Riot Games. VALORANT is a trademark of Riot Games,
            Inc. MIT licensed.
          </p>
        </section>
      </div>

      <div className="settings__col">
        <section className="card settings__section">
          <h2 className="card-title">Overlay</h2>
          <label className="switch">
            <input
              type="checkbox"
              checked={settings.overlayEnabled}
              onChange={(event) => onChange({ overlayEnabled: event.target.checked })}
            />
            <span>
              Show the overlay during agent select and matches
              <span className="switch__hint">
                While a game is on, hold the scoreboard key to look at the panel.
              </span>
            </span>
          </label>

          <div className="field">
            <span className="field-label">Scoreboard key</span>
            <div className="settings__key">
              <button
                type="button"
                className={capturing ? "keycap keycap--armed" : "keycap"}
                onClick={startCapture}
              >
                {capturing ? "PRESS A KEY…" : hotkeyLabel(settings.overlayHotkey)}
              </button>
              <span className="field-hint">
                Hold to show, release to hide — the same gesture as the game&apos;s
                scoreboard. Only observed, never sent to the game.
              </span>
            </div>
          </div>

          <label className="switch">
            <input
              type="checkbox"
              checked={settings.overlayClickThrough}
              onChange={(event) =>
                onChange({ overlayClickThrough: event.target.checked })
              }
            />
            <span>Click-through (the game keeps focus)</span>
          </label>

          <div className="field">
            <span className="field-label">Overlay position</span>
            <div className="settings__position">
              <label className="field">
                <span className="field-label">Top margin</span>
                <input
                  type="number"
                  min={0}
                  max={4096}
                  step={4}
                  value={settings.overlayTop}
                  onChange={(event) =>
                    onChange({ overlayTop: Number(event.target.value) || 0 })
                  }
                />
              </label>
              <label className="field">
                <span className="field-label">Right margin</span>
                <input
                  type="number"
                  min={0}
                  max={4096}
                  step={4}
                  value={settings.overlayRight}
                  onChange={(event) =>
                    onChange({ overlayRight: Number(event.target.value) || 0 })
                  }
                />
              </label>
              <button
                type="button"
                className="button ghost"
                onClick={() =>
                  onChange({ overlayTop: DEFAULT_TOP, overlayRight: DEFAULT_RIGHT })
                }
              >
                Dock under kill feed
              </button>
            </div>
            <span className="field-hint">
              The panel is clamped under VALORANT&apos;s kill feed whatever these
              values say. To move it with the mouse, turn click-through off, drag
              the panel by its title bar, then turn click-through back on.
            </span>
          </div>
        </section>

        <section className="card settings__section">
          <h2 className="card-title">System</h2>
          <dl className="settings__facts">
            <div>
              <dt>Mode</dt>
              <dd>{diagnostics?.mode ?? meta?.mode ?? "—"}</dd>
            </div>
            <div>
              <dt>Requests</dt>
              <dd>{diagnostics?.requests ?? 0}</dd>
            </div>
            <div>
              <dt>Cached players</dt>
              <dd>{diagnostics?.cacheEntries ?? 0}</dd>
            </div>
            <div>
              <dt>Assets</dt>
              <dd>{diagnostics?.assetsReady ? "ready" : "pending"}</dd>
            </div>
            <div>
              <dt>Scoreboard key</dt>
              <dd>{hotkeyLabel(diagnostics?.hotkey ?? settings.overlayHotkey)}</dd>
            </div>
            <div>
              <dt>Version</dt>
              <dd>{meta?.version ?? "—"}</dd>
            </div>
          </dl>
        </section>


      </div>
    </div>
  );
});

interface DiagnosticsBarProps {
  diagnostics: Diagnostics | null;
}

/**
 * Bottom strip: the cost of running the tracker, not its status — the top bar
 * already says which phase we are in. A failure note is surfaced here so a
 * degraded engine is never silent.
 */
export const DiagnosticsBar = memo(function DiagnosticsBar({
  diagnostics,
}: DiagnosticsBarProps) {
  if (!diagnostics) {
    return <footer className="diagnostics">starting…</footer>;
  }
  const trouble =
    /fail|unavailable|reject|expired|waiting|unreadable/i.test(diagnostics.note) &&
    diagnostics.note;
  return (
    <footer className="diagnostics">
      <span>{diagnostics.requests} requests</span>
      <span>{diagnostics.pollMs} ms poll</span>
      <span>{diagnostics.cacheEntries} cached</span>
      <span>{diagnostics.assetsReady ? "assets ready" : "assets pending"}</span>
      <span>
        {diagnostics.hotkey} ·{" "}
        {diagnostics.overlayVisible ? "overlay shown" : "overlay hidden"}
      </span>
      {trouble ? <span className="warn">{trouble}</span> : null}
      {diagnostics.assetErrors.length > 0 ? (
        <span className="warn">{diagnostics.assetErrors.join(", ")}</span>
      ) : null}
      <span className="diagnostics-note">
        {diagnostics.mode === "mock" ? "mock data" : `live · ${diagnostics.phase}`}
      </span>
    </footer>
  );
});
