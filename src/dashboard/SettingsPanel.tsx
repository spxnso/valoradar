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
}

const POLL_FIELDS: { key: keyof Settings; label: string; hint: string }[] = [
  { key: "pollMenuMs", label: "Menu poll", hint: "only a state probe runs" },
  {
    key: "pollAgentSelectMs",
    label: "Agent select poll",
    hint: "how fast locked agents appear",
  },
  { key: "pollMatchMs", label: "Match poll", hint: "state only, stats are cached" },
];

/** Settings form: region, overlay behaviour and poll intervals. */
export const SettingsPanel = memo(function SettingsPanel({
  settings,
  meta,
  onChange,
  onRefresh,
  busy,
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
    <section className="card settings-card">
      <h2 className="card-title">Settings</h2>

      <label className="field">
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

      <label className="switch">
        <input
          type="checkbox"
          checked={settings.overlayEnabled}
          onChange={(event) => onChange({ overlayEnabled: event.target.checked })}
        />
        <span>Show the overlay during agent select and matches</span>
      </label>

      <div className="field">
        <span className="field-label">Scoreboard key</span>
        <div className="field-row field-row--hotkey">
          <button
            type="button"
            className={capturing ? "button" : "button ghost"}
            onClick={startCapture}
          >
            {capturing ? "Press a key…" : hotkeyLabel(settings.overlayHotkey)}
          </button>
          <span className="field-hint">
            Hold this key to show the overlay, release to hide it — the panel
            behaves like the game&apos;s own scoreboard. Tab by default; pick
            whatever your scoreboard is bound to. VALORADAR only observes the key
            locally: it never sends input and never takes focus from the game.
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
        <span>Click-through overlay (the game keeps focus)</span>
      </label>

      <label className="switch">
        <input
          type="checkbox"
          checked={settings.deepStats}
          onChange={(event) => onChange({ deepStats: event.target.checked })}
        />
        <span>
          Fetch K/D and headshot stats (5 requests per unknown player; cached
          on disk)
        </span>
      </label>

      <div className="field">
        <span className="field-label">Overlay position</span>
        <div className="field-row">
          <label className="field">
            <span className="field-hint">Top margin (px)</span>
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
            <span className="field-hint">Right margin (px)</span>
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
          <label className="field">
            <span className="field-hint">Reset</span>
            <button
              type="button"
              className="button ghost"
              onClick={() =>
                onChange({ overlayTop: DEFAULT_TOP, overlayRight: DEFAULT_RIGHT })
              }
            >
              Dock under the kill feed
            </button>
          </label>
        </div>
        <span className="field-hint">
          The panel sits under VALORANT&apos;s kill feed and is clamped there
          whatever these values say. To move it with the mouse, turn click-through
          off, drag the panel by its title bar, then turn click-through back on —
          the position is saved as you drag.
        </span>
      </div>

      <div className="field-row">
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
                onChange({ [field.key]: Number(event.target.value) } as Partial<Settings>)
              }
            />
            <span className="field-hint">{field.hint}</span>
          </label>
        ))}
      </div>

      <button className="button" onClick={onRefresh} disabled={busy}>
        {busy ? "Refreshing…" : "Refresh profile now"}
      </button>
    </section>
  );
});

interface DiagnosticsBarProps {
  diagnostics: Diagnostics | null;
}

/** Bottom strip: what the backend is doing, and how much it has cost. */
export const DiagnosticsBar = memo(function DiagnosticsBar({
  diagnostics,
}: DiagnosticsBarProps) {
  if (!diagnostics) {
    return <footer className="diagnostics">starting…</footer>;
  }
  return (
    <footer className="diagnostics">
      <span>{diagnostics.mode}</span>
      <span>{diagnostics.phase}</span>
      <span>{diagnostics.requests} requests</span>
      <span>{diagnostics.pollMs} ms poll</span>
      <span>{diagnostics.hotkey}</span>
      <span>{diagnostics.overlayVisible ? "overlay shown" : "overlay hidden"}</span>
      <span>{diagnostics.cacheEntries} cached players</span>
      <span>{diagnostics.assetsReady ? "assets ready" : "assets pending"}</span>
      {diagnostics.assetErrors.length > 0 ? (
        <span className="warn">{diagnostics.assetErrors.join(", ")}</span>
      ) : null}
      <span className="diagnostics-note">{diagnostics.note}</span>
    </footer>
  );
});
