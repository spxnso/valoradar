import { memo, useCallback, useEffect, useState } from "react";
import { setApiKey, setRsoConfig } from "../lib/api";
import { hotkeyLabel, hotkeyName } from "../lib/hotkey";
import type { Diagnostics, Meta, Settings } from "../lib/types";
import { UpdateSection, type UpdateControls } from "./updates";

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
  /** Receives the fresh meta after a key change, so search re-reads it. */
  onMeta: (meta: Meta) => void;
  /** Update state and actions, owned by the dashboard root. */
  updates: UpdateControls;
}

/** Turns the command's failure code into something a player can act on. */
function keyErrorText(reason: unknown): string {
  const text = String(reason);
  return text.includes("bad-key-format")
    ? "That key is too short — paste the full key from the HenrikDev Discord."
    : "Couldn't save the key — try again.";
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
  onMeta,
  updates,
}: SettingsPanelProps) {
  const [capturing, setCapturing] = useState(false);
  const [keyInput, setKeyInput] = useState("");
  const [keyState, setKeyState] = useState<"idle" | "saving" | "saved" | "cleared" | "error">(
    "idle",
  );
  const [keyError, setKeyError] = useState("");

  // The key is write-only from the UI's point of view: Rust never returns it, so
  // the field starts empty and only ever carries what the user just typed.
  const saveApiKey = useCallback(() => {
    const key = keyInput.trim();
    if (key.length === 0) return;
    setKeyState("saving");
    setApiKey(key).then(
      (meta) => {
        setKeyState("saved");
        setKeyInput("");
        onMeta(meta);
        onRefresh();
      },
      (reason: unknown) => {
        setKeyState("error");
        setKeyError(keyErrorText(reason));
      },
    );
  }, [keyInput, onMeta, onRefresh]);

  const clearApiKey = useCallback(() => {
    setKeyState("saving");
    setApiKey("").then(
      (meta) => {
        setKeyState("cleared");
        setKeyInput("");
        onMeta(meta);
        onRefresh();
      },
      (reason: unknown) => {
        setKeyState("error");
        setKeyError(keyErrorText(reason));
      },
    );
  }, [onMeta, onRefresh]);

  // RSO config is write-only like the community key: Rust never returns the
  // secret, so the fields start empty and only carry what was just typed.
  const [rsoClientId, setRsoClientId] = useState("");
  const [rsoClientSecret, setRsoClientSecret] = useState("");
  const [rsoRedirectUri, setRsoRedirectUri] = useState("valoradar://rso-callback");
  const [rsoState, setRsoState] = useState<"idle" | "saving" | "error">("idle");
  const [rsoError, setRsoError] = useState("");

  const saveRsoConfig = useCallback(() => {
    setRsoState("saving");
    setRsoError("");
    setRsoConfig(rsoClientId.trim(), rsoClientSecret.trim(), rsoRedirectUri.trim()).then(
      (next) => {
        setRsoState("idle");
        setRsoClientId("");
        setRsoClientSecret("");
        onMeta(next);
      },
      (reason: unknown) => {
        setRsoState("error");
        setRsoError(String(reason));
      },
    );
  }, [rsoClientId, rsoClientSecret, rsoRedirectUri, onMeta]);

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

        <UpdateSection controls={updates} version={meta?.version ?? ""} />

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

        <section className="card settings__section">
          <h2 className="card-title">Global search</h2>
          <p className="settings__copy">
            Searching any player by Riot ID uses the community HenrikDev API, which
            needs a free personal key. Without one, search only covers players
            already in your local cache.
          </p>
          <label className="field">
            <span className="field-label">HenrikDev API key</span>
            <input
              className="field-input"
              type="password"
              autoComplete="off"
              spellCheck={false}
              placeholder={
                meta?.henrikConfigured
                  ? "paste a new key to replace the stored one"
                  : "paste your key"
              }
              value={keyInput}
              onChange={(event) => {
                setKeyInput(event.target.value);
                setKeyState("idle");
              }}
            />
            <span className="field-hint">
              Get it from the HenrikDev Discord (api.henrikdev.xyz). It is stored in
              <code> henrik.json</code> in the app data folder, only ever sent to
              that API, and never shown again after saving.
            </span>
          </label>
          <div className="settings__actions">
            <button
              type="button"
              className="btn"
              disabled={keyState === "saving" || keyInput.trim().length === 0}
              onClick={saveApiKey}
            >
              {keyState === "saving" ? "Saving…" : "Save key"}
            </button>
            <button
              type="button"
              className="btn btn--ghost"
              disabled={
                keyState === "saving" ||
                (!meta?.henrikConfigured && keyState !== "saved")
              }
              onClick={clearApiKey}
            >
              Clear
            </button>
            <span className="field-hint">
              {keyState === "error"
                ? keyError
                : keyState === "saved"
                  ? "Key saved. Global search is live."
                  : keyState === "cleared"
                    ? "Key cleared. Global search is off."
                    : meta?.henrikConfigured
                      ? "Key configured."
                      : "No key configured."}
            </span>
          </div>
          <p className="settings__copy settings__copy--muted">
            Lookups are region-scoped: Riot IDs are not unique across regions, so a
            player found in EU may not exist in NA. You can switch region from the
            profile page.
          </p>
        </section>

        {meta?.authMethod === "rso" ? (
          <section className="card settings__section">
            <h2 className="card-title">Riot Sign-On</h2>
            <p className="settings__copy">
              This build authenticates with Riot&apos;s SSO. Paste the client
              credentials from the Riot Developer Portal; the redirect URI must
              match the portal entry exactly.
            </p>
            <label className="field">
              <span className="field-label">Client ID</span>
              <input
                className="field-input"
                type="text"
                autoComplete="off"
                spellCheck={false}
                value={rsoClientId}
                onChange={(event) => setRsoClientId(event.target.value)}
              />
            </label>
            <label className="field">
              <span className="field-label">Client secret</span>
              <input
                className="field-input"
                type="password"
                autoComplete="off"
                spellCheck={false}
                value={rsoClientSecret}
                onChange={(event) => setRsoClientSecret(event.target.value)}
              />
              <span className="field-hint">
                Stored in <code>rso.json</code>, never shown again after saving.
              </span>
            </label>
            <label className="field">
              <span className="field-label">Redirect URI</span>
              <input
                className="field-input"
                type="text"
                autoComplete="off"
                spellCheck={false}
                value={rsoRedirectUri}
                onChange={(event) => setRsoRedirectUri(event.target.value)}
              />
            </label>
            <div className="settings__actions">
              <button
                type="button"
                className="btn"
                disabled={
                  rsoState === "saving" ||
                  !rsoClientId.trim() ||
                  !rsoClientSecret.trim() ||
                  !rsoRedirectUri.trim()
                }
                onClick={saveRsoConfig}
              >
                {rsoState === "saving" ? "Saving…" : "Save configuration"}
              </button>
              <span className="field-hint">
                {rsoState === "error"
                  ? rsoError
                  : meta.rsoConfigured
                    ? "Configuration stored."
                    : "No configuration stored."}
              </span>
            </div>
          </section>
        ) : null}

      </div>

      <div className="settings__col">
        {meta?.authMethod !== "rso" ? (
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
        ) : null}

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
              <dt>Game focused</dt>
              <dd>
                {diagnostics?.gameFocused ? "yes · overlay armed" : "no · overlay stays hidden"}
              </dd>
            </div>
            <div>
              <dt>Version</dt>
              <dd>{meta?.version ?? "—"}</dd>
            </div>
          </dl>
        </section>

        <section className="card settings__section settings__about">
          <h2 className="card-title">About</h2>
          <p className="settings__copy">
            Valoradar is an unofficial, read-only companion. It talks to Riot&apos;s
            {meta?.authMethod === "rso" ? " Sign-On and game APIs" : " local client API"},
            never to game memory, and never sends input.
          </p>
          <p className="settings__copy">
            Not affiliated with Riot Games. VALORANT is a trademark of Riot Games,
            Inc. MIT licensed.
          </p>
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
