import { memo, useCallback, useEffect, useState } from "react";
import { hotkeyLabel, hotkeyName } from "../lib/hotkey";
import type { Meta, Settings } from "../lib/types";

interface OnboardingProps {
  settings: Settings;
  meta: Meta | null;
  onChange: (patch: Partial<Settings>) => void;
  onFinish: () => void;
}

const DESKTOP_STEPS = ["Region", "Scoreboard key", "Overlay"] as const;
const RSO_STEPS = ["Region"] as const;

/**
 * First-run flow: region, scoreboard key, overlay placement.
 *
 * Every step has a valid default, so there is no dead end: the player can press
 * Continue three times and start tracking. Choices are persisted through the
 * normal settings channel as they are made.
 */
export const Onboarding = memo(function Onboarding({
  settings,
  meta,
  onChange,
  onFinish,
}: OnboardingProps) {
  const [step, setStep] = useState(0);
  const [capturing, setCapturing] = useState(false);
  // The RSO build (Android) has no scoreboard key and no overlay: its first-run
  // flow is the region only, and sign-in happens on the dashboard afterwards.
  const rso = meta?.authMethod === "rso";
  const steps: readonly string[] = rso ? RSO_STEPS : DESKTOP_STEPS;
  const lastStep = steps.length - 1;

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

  const next = useCallback(() => {
    setStep((current) => {
      if (current >= lastStep) {
        onFinish();
        return current;
      }
      return current + 1;
    });
  }, [onFinish, lastStep]);

  const back = useCallback(() => {
    setStep((current) => (current === 0 ? current : current - 1));
  }, []);

  return (
    <div className="onboarding">
      <header className="onboarding__top">
        <span className="brand">
          <span className="brand__mark" />
          VALORADAR
        </span>
        <span className="onboarding__step">
          STEP {step + 1}/{steps.length} · {steps[step].toUpperCase()}
        </span>
      </header>

      <main className="onboarding__body">
        {step === 0 ? (
          <section className="onboarding__pane">
            <p className="eyebrow">01 / REGION</p>
            <h1 className="onboarding__title">Where do you play?</h1>
            <p className="onboarding__lead">
              The region decides which Riot shard Valoradar talks to for ranks and
              match history. It can be changed later in Settings.
            </p>
            <div className="region-grid" role="radiogroup" aria-label="Region">
              {(meta?.regions ?? []).map((region) => (
                <button
                  key={region.id}
                  type="button"
                  role="radio"
                  aria-checked={settings.region === region.id}
                  className={
                    settings.region === region.id
                      ? "region-card region-card--active"
                      : "region-card"
                  }
                  onClick={() => onChange({ region: region.id })}
                >
                  <span className="region-card__id">{region.id.toUpperCase()}</span>
                  <span className="region-card__label">{region.label}</span>
                </button>
              ))}
            </div>
          </section>
        ) : null}

        {step === 1 && !rso ? (
          <section className="onboarding__pane">
            <p className="eyebrow">02 / SCOREBOARD KEY</p>
            <h1 className="onboarding__title">Hold to look</h1>
            <p className="onboarding__lead">
              The overlay is the game&apos;s scoreboard for your party: it appears
              while you hold one key and disappears when you let go. Bind it to the
              key your scoreboard uses in VALORANT — Tab by default.
            </p>
            <div className="onboarding__key">
              <button
                type="button"
                className={capturing ? "keycap keycap--armed" : "keycap"}
                onClick={() => setCapturing(true)}
              >
                {capturing ? "PRESS A KEY…" : hotkeyLabel(settings.overlayHotkey)}
              </button>
              <span className="onboarding__hint">
                Valoradar only observes the key locally. It never sends input to the
                game, never steals focus and never reads game memory.
              </span>
            </div>
          </section>
        ) : null}

        {step === 2 && !rso ? (
          <section className="onboarding__pane">
            <p className="eyebrow">03 / OVERLAY</p>
            <h1 className="onboarding__title">Where should it sit?</h1>
            <p className="onboarding__lead">
              The panel docks under VALORANT&apos;s kill feed in the top-right corner
              and is clamped there, so it can never cover the feed. Fine-tune the
              margins here or drag it later.
            </p>
            <div className="placement">
              <div className="placement__screen" aria-hidden="true">
                <div className="placement__killfeed">KILL FEED</div>
                <div
                  className="placement__panel"
                  style={{
                    top: `${Math.min(78, 26 + settings.overlayTop / 40)}%`,
                    right: `${Math.min(12, settings.overlayRight / 8)}%`,
                  }}
                >
                  320 × 412
                </div>
              </div>
              <div className="placement__fields">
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
              </div>
            </div>
          </section>
        ) : null}
      </main>

      <footer className="onboarding__foot">
        <div className="onboarding__dots" aria-hidden="true">
          {steps.map((label, index) => (
            <span
              key={label}
              className={index <= step ? "dot dot--on" : "dot"}
            />
          ))}
        </div>
        <span className="spacer" />
        {step > 0 ? (
          <button type="button" className="button ghost" onClick={back}>
            Back
          </button>
        ) : null}
        <button type="button" className="button" onClick={next}>
          {step >= lastStep ? (rso ? "Continue to sign-in" : "Start tracking") : "Continue"}
        </button>
      </footer>
    </div>
  );
});
