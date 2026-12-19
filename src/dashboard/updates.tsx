import { memo, useCallback, useEffect } from "react";
import { openReleaseLink } from "../lib/api";
import { Markdown } from "../lib/markdown";
import type { UpdateState } from "../lib/store";

/** Everything the update UI needs, handed down from the dashboard root. */
export interface UpdateControls {
  state: UpdateState;
  busy: boolean;
  error: string;
  onCheck: () => void;
  onInstall: () => void;
  onOpenDialog: () => void;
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
 * Modal prompt shown on launch (when a newer signed build exists) and when
 * the settings check finds one. The release notes are remote markdown, so
 * they render through the element-only renderer and links open via Rust,
 * which allowlists the host. Escape or the backdrop dismisses it.
 */
export const UpdateDialog = memo(function UpdateDialog({
  controls,
  open,
  onClose,
}: {
  controls: UpdateControls;
  open: boolean;
  onClose: () => void;
}) {
  const { state, busy, error, onInstall } = controls;
  const status = state.status;

  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const handleLink = useCallback((url: string) => {
    void openReleaseLink(url).catch(() => undefined);
  }, []);

  if (!open || !status?.available || !status.version) return null;
  const pct = progressPct(state);
  return (
    <div
      className="update-backdrop"
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div className="update-dialog" role="dialog" aria-modal="true" aria-label="Update available">
        <header className="update-dialog__header">
          <span className="brand__mark" aria-hidden="true" />
          <h2 className="update-dialog__title">A new update is available</h2>
          <span className="update-dialog__versions">
            {status.currentVersion} → {status.version}
          </span>
        </header>
        <div className="update-dialog__notes">
          {status.notes ? (
            <Markdown text={status.notes} onLink={handleLink} />
          ) : (
            <p className="update-dialog__empty">No release notes.</p>
          )}
        </div>
        {state.progress ? (
          <div className="update-dialog__progress">
            <div className="update-progress">
              <div
                className="update-progress__fill"
                style={{ width: `${pct ?? 100}%` }}
              />
            </div>
            <span className="update-dialog__progress-text">
              Downloading… {progressText(state)}
            </span>
          </div>
        ) : null}
        {state.installed ? (
          <p className="update-dialog__staged">
            Update staged — restart Valoradar to apply it.
          </p>
        ) : null}
        <footer className="update-dialog__footer">
          <span className="update-dialog__error">{error}</span>
          {state.installed ? (
            <button className="button" onClick={onClose}>
              Close
            </button>
          ) : (
            <>
              <button className="button ghost" onClick={onClose} disabled={busy}>
                Later
              </button>
              <button className="button" onClick={onInstall} disabled={busy}>
                {busy ? `Installing…${pct !== null ? ` ${pct}%` : ""}` : "Install update"}
              </button>
            </>
          )}
        </footer>
      </div>
    </div>
  );
});

/** Settings card: installed version, manual check, link to the dialog. */
export const UpdateSection = memo(function UpdateSection({
  controls,
  version,
}: {
  controls: UpdateControls;
  version: string;
}) {
  const { state, busy, error, onCheck, onOpenDialog } = controls;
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
            {status?.available && !state.installed ? (
              <button className="button ghost" onClick={onOpenDialog} disabled={busy}>
                View update
              </button>
            ) : null}
          </div>
        </>
      )}
    </section>
  );
});
