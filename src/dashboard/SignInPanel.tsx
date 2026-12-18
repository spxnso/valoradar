import { memo, useCallback, useState } from "react";
import { rsoLogin, rsoLogout, setRsoConfig } from "../lib/api";
import { useSnapshot } from "../lib/store";
import type { Meta } from "../lib/types";

interface SignInPanelProps {
  meta: Meta | null;
  onMeta: (meta: Meta) => void;
}

/**
 * Riot Sign-On card for the RSO auth source (Android). Rendered only when
 * `meta.authMethod === "rso"`; the desktop lockfile flow never sees it.
 *
 * Signed-in state is derived from the snapshot: Rust clears `selfPuuid` on
 * sign-out, so no session knowledge lives in the frontend. The client secret
 * is write-only — Rust never returns it, exactly like the HenrikDev key.
 */
export const SignInPanel = memo(function SignInPanel({ meta, onMeta }: SignInPanelProps) {
  const snapshot = useSnapshot();
  const [clientId, setClientId] = useState("");
  const [clientSecret, setClientSecret] = useState("");
  const [redirectUri, setRedirectUri] = useState("valoradar://rso-callback");
  const [state, setState] = useState<"idle" | "saving" | "opening" | "error">("idle");
  const [error, setError] = useState("");

  const saveConfig = useCallback(() => {
    setState("saving");
    setError("");
    setRsoConfig(clientId.trim(), clientSecret.trim(), redirectUri.trim()).then(
      (next) => {
        setState("idle");
        setClientId("");
        setClientSecret("");
        onMeta(next);
      },
      (reason: unknown) => {
        setState("error");
        setError(String(reason));
      },
    );
  }, [clientId, clientSecret, redirectUri, onMeta]);

  const login = useCallback(() => {
    setState("opening");
    setError("");
    rsoLogin().then(
      () => setState("idle"),
      (reason: unknown) => {
        setState("error");
        setError(String(reason));
      },
    );
  }, []);

  const logout = useCallback(() => {
    void rsoLogout().catch(() => undefined);
  }, []);

  if (meta?.authMethod !== "rso") return null;

  const signedIn = snapshot.selfPuuid.length > 0;

  if (signedIn) {
    return (
      <section className="card settings__section signin">
        <h2 className="card-title">Riot account</h2>
        <p className="settings__copy">
          Signed in as <strong>{snapshot.selfName || "your Riot account"}</strong> via
          Riot Sign-On. Live agent select and match state appear while Valoradar is
          open.
        </p>
        <div className="settings__actions">
          <button type="button" className="button ghost" onClick={logout}>
            Sign out
          </button>
        </div>
      </section>
    );
  }

  if (!meta.rsoConfigured) {
    return (
      <section className="card settings__section signin">
        <h2 className="card-title">Connect Riot Sign-On</h2>
        <p className="settings__copy">
          This build signs in with Riot&apos;s SSO instead of the PC client lockfile.
          Register an application in the Riot Developer Portal, then paste its
          credentials here. The redirect URI must match the portal entry exactly.
        </p>
        <label className="field">
          <span className="field-label">Client ID</span>
          <input
            className="field-input"
            type="text"
            autoComplete="off"
            spellCheck={false}
            value={clientId}
            onChange={(event) => setClientId(event.target.value)}
          />
        </label>
        <label className="field">
          <span className="field-label">Client secret</span>
          <input
            className="field-input"
            type="password"
            autoComplete="off"
            spellCheck={false}
            value={clientSecret}
            onChange={(event) => setClientSecret(event.target.value)}
          />
          <span className="field-hint">
            Stored in <code>rso.json</code> in the app data folder and never shown
            again.
          </span>
        </label>
        <label className="field">
          <span className="field-label">Redirect URI</span>
          <input
            className="field-input"
            type="text"
            autoComplete="off"
            spellCheck={false}
            value={redirectUri}
            onChange={(event) => setRedirectUri(event.target.value)}
          />
        </label>
        <div className="settings__actions">
          <button
            type="button"
            className="button"
            disabled={
              state === "saving" ||
              !clientId.trim() ||
              !clientSecret.trim() ||
              !redirectUri.trim()
            }
            onClick={saveConfig}
          >
            {state === "saving" ? "Saving…" : "Save configuration"}
          </button>
          <span className="field-hint">
            {state === "error" ? error : "All three fields are required."}
          </span>
        </div>
      </section>
    );
  }

  return (
    <section className="card settings__section signin">
      <h2 className="card-title">Sign in with Riot</h2>
      <p className="settings__copy">
        Valoradar opens Riot&apos;s sign-in page in your browser. Complete it there and
        return here — the redirect is picked up automatically.
      </p>
      <div className="settings__actions">
        <button
          type="button"
          className="button"
          onClick={login}
          disabled={state === "opening"}
        >
          {state === "opening" ? "Opening browser…" : "Sign in with Riot"}
        </button>
        <span className="field-hint">{state === "error" ? error : null}</span>
      </div>
    </section>
  );
});
