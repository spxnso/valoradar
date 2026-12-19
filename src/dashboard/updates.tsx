import { memo, useState } from "react";
import type { UpdateState } from "../lib/store";

/** Everything the update UI needs, handed down from the dashboard root. */
export interface UpdateControls {
  state: UpdateState;
  busy: boolean;
  error: string;
  onCheck: () => void;
  onInstall: () => void;
}

/** Whole percents of the download, or null while the total is unknown. */
function progressPct(state: UpdateState): number | null {
  const progress = state.progress;
  if (!progress?.total) return null;
  return Math.min(100, Math.round((progress.downloaded / progress.total) * 100));
}

function progressText(state: UpdateState): string {
  const progress = state.progress;
  if (!progress) return "";
  const pct = progressPct(state);
  return pct !== null ? `${pct}%` : `${Math.round(progress.downloaded / 1024)} KB`;
}

/**
 * Slim strip in the banner stack when a newer signed build exists. Dismissing
 * hides it for the session only; the settings card always tells the truth.
 */
export const UpdateBanner = memo(function UpdateBanner({
  controls,
}: {
  controls: UpdateControls;
}) {
  const [dismissed, setDismissed] = useState(false);
  const { state, busy, onInstall } = controls;
  const status = state.status;
  if (!status?.available || dismissed) return null;
  return (
    <div className="update-banner" role="status">
      <span className="update-banner__text">
        {state.installed
          ? `Update ${status.version} is staged — restart Valoradar to apply it.`
          : state.progress
            ? `Downloading ${status.version}… ${progressText(state)}`
            : `Valoradar ${status.version} is available.`}
      </span>
      {state.installed ? null : (
        <button className="button" onClick={onInstall} disabled={busy}>
          {busy ? "Installing…" : "Install"}
        </button>
      )}
      <button className="button ghost" onClick={() => setDismissed(true)}>
        Dismiss
      </button>
    </div>
  );
});

/** Settings card: installed version, manual check, install with progress. */
export const UpdateSection = memo(function UpdateSection({
  controls,
  version,
}: {
  controls: UpdateControls;
  version: string;
}) {
  const { state, busy, error, onCheck, onInstall } = controls;
  const status = state.status;
  return (
    <section className="card settings__section">
      <h2 className="card-title">Updates</h2>
      <p className="settings__copy">
        Installed version <strong>{version}</strong>.
      </p>
      {status && !status.supported ? (
        <p className="settings__copy settings__copy--muted">
          This build updates through the store that distributed it.
        </p>
      ) : (
        <>
          {status?.available && status.version ? (
            <p className="settings__copy">
              Version {status.version} is available
              {status.date ? ` (${status.date})` : ""}.
            </p>
          ) : null}
          {status && !status.available ? (
            <p className="settings__copy settings__copy--muted">
              No newer build right now.
            </p>
          ) : null}
          {status?.notes ? (
            <p className="settings__copy settings__copy--muted update-notes">
              {status.notes}
            </p>
          ) : null}
          {state.progress ? (
            <>
              <div className="update-progress">
                <div
                  className="update-progress__fill"
                  style={{ width: `${progressPct(state) ?? 100}%` }}
                />
              </div>
              <p className="settings__copy settings__copy--muted">
                Downloading… {progressText(state)}
              </p>
            </>
          ) : null}
          {state.installed ? (
            <p className="settings__copy">
              Update staged — restart Valoradar to apply it.
            </p>
          ) : null}
          {error ? (
            <p className="settings__copy settings__copy--muted">{error}</p>
          ) : null}
          <div className="settings__actions">
            <button className="button" onClick={onCheck} disabled={busy}>
              {busy && !state.progress ? "Checking…" : "Check for updates"}
            </button>
            {status?.available && !state.installed && !state.progress ? (
              <button className="button" onClick={onInstall} disabled={busy}>
                Download and install
              </button>
            ) : null}
          </div>
        </>
      )}
    </section>
  );
});
