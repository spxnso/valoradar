import { memo } from "react";
import type { Diagnostics, Meta, OverlayCorner, Settings } from "../lib/types";

/** Must match `settings::OVERLAY_CORNERS` in Rust. */
const OVERLAY_CORNERS: OverlayCorner[] = [
  "top-right",
  "top-left",
  "bottom-right",
  "bottom-left",
];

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

      <label className="field">
        <span className="field-label">Overlay position</span>
        <select
          value={settings.overlayCorner}
          onChange={(event) =>
            onChange({ overlayCorner: event.target.value as OverlayCorner })
          }
        >
          {OVERLAY_CORNERS.map((corner) => (
            <option key={corner} value={corner}>
              {corner.replace("-", " ")}
            </option>
          ))}
        </select>
        <span className="field-hint">
          The overlay docks to this corner of the primary monitor, 18 px in.
        </span>
      </label>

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
      <span>{diagnostics.cacheEntries} cached players</span>
      <span>{diagnostics.assetsReady ? "assets ready" : "assets pending"}</span>
      {diagnostics.assetErrors.length > 0 ? (
        <span className="warn">{diagnostics.assetErrors.join(", ")}</span>
      ) : null}
      <span className="diagnostics-note">{diagnostics.note}</span>
    </footer>
  );
});
