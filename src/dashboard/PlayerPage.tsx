/**
 * Player page: the own profile, a player met in a lobby, or anyone found by
 * Riot ID. All three render the same hero, roll-ups and match list.
 */
import { useCallback, useEffect, useState } from "react";
import { getPlayerProfile, lookupPlayer } from "../lib/api";
import type { PlayerProfile } from "../lib/types";
import { ProfileHero, playerHero } from "./hero";
import {
  AgentRoll,
  EmptyState,
  MapRoll,
  MatchTable,
  RrChart,
  StatusBanner,
  WeaponRoll,
} from "./panels";

/** What the page should load. */
export type PlayerTarget =
  | { kind: "puuid"; puuid: string }
  | { kind: "riot-id"; region: string; name: string; tag: string };

interface PlayerPageProps {
  target: PlayerTarget;
  /** Riot ID shown while the page loads (the roster already knows it). */
  fallbackName?: string;
  onBack: () => void;
  onOpenMatch: (matchId: string) => void;
  /** Lets the page switch region when a Riot ID lives elsewhere. */
  region?: string;
  onRegionChange?: (region: string) => void;
  regions?: { id: string; label: string }[];
  /** Opens Settings, used by the "no key" empty state. */
  onOpenSettings?: () => void;
}

/** Short headline per provider failure code. */
function failureTitle(code: string): string {
  // Rejections arrive as a code, sometimes with a prefix: take the tail.
  const trimmed = code.slice(code.lastIndexOf(":") + 1).trim();
  switch (trimmed) {
    case "no-key":
      return "Global search is off";
    case "not-found":
      return "Account not found";
    case "bad-key":
      return "The API key was rejected";
    case "rate-limited":
      return "Rate limit reached";
    case "transport":
      return "Community API unreachable";
    default:
      return "Could not load this profile";
  }
}

/** Human explanation per provider failure code. */
function failureText(code: string, region: string): string {
  // Rejections arrive as a code, sometimes with a prefix: take the tail.
  const trimmed = code.slice(code.lastIndexOf(":") + 1).trim();
  switch (trimmed) {
    case "no-key":
      return "Global search needs a free API key. Add one in Settings to look up any Riot ID.";
    case "not-found":
      return `No account with that Riot ID in ${region.toUpperCase()}. Riot IDs are not unique across regions — try another one here.`;
    case "bad-key":
      return "The community API rejected the stored key. Replace it in Settings.";
    case "rate-limited":
      return "The community API rate limit is reached. Wait a few seconds and try again.";
    case "no-riot-id":
      return "Type a Riot ID as name#tag to search.";
    case "no-session":
      return "Sign in to the Riot client to read your own profile.";
    default:
      return `${trimmed} — Riot may not expose data for this player.`;
  }
}

/**
 * Loads one profile. A local player is read through the game API (no key), a
 * searched one through the keyed API; both land in the same `PlayerProfile`.
 */
async function loadProfile(target: PlayerTarget): Promise<PlayerProfile> {
  if (target.kind === "puuid") {
    return getPlayerProfile(target.puuid);
  }
  return lookupPlayer(target.region, target.name, target.tag);
}

export function PlayerPage({
  target,
  fallbackName,
  onBack,
  onOpenMatch,
  region,
  onRegionChange,
  regions = [],
  onOpenSettings,
}: PlayerPageProps) {
  const [profile, setProfile] = useState<PlayerProfile | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [attempt, setAttempt] = useState(0);

  const key = JSON.stringify(target);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError("");
    loadProfile(target)
      .then((next) => {
        if (!cancelled) setProfile(next);
      })
      .catch((cause: unknown) => {
        if (!cancelled) setError(String(cause));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // `key` carries every field of the target.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, attempt]);

  const retry = useCallback(() => setAttempt((value) => value + 1), []);
  const searched = target.kind === "riot-id";
  const activeRegion = region ?? (searched ? target.region : "");

  return (
    <div className="player-page">
      <button className="link player-page__back" onClick={onBack}>
        ← Back
      </button>

      {error ? (
        <div className="player-page__error">
          <StatusBanner
            tone={error.includes("no-key") ? "info" : "warn"}
            title={failureTitle(error)}
            detail={failureText(error, activeRegion || "this region")}
          />
          <div className="player-page__error-actions">
            <button className="button" onClick={retry}>
              Try again
            </button>
            {searched && regions.length > 0 && onRegionChange ? (
              <label className="player-page__region">
                <span>Region</span>
                <select
                  value={target.region}
                  onChange={(event) =>
                    onRegionChange(event.target.value)
                  }
                >
                  {regions.map((entry) => (
                    <option key={entry.id} value={entry.id}>
                      {entry.label}
                    </option>
                  ))}
                </select>
              </label>
            ) : null}
          </div>
          {error.includes("no-key") && onOpenSettings ? (
            <section className="card settings-cta">
              <h2 className="card-title">Unlock global search</h2>
              <p className="settings__copy">
                Any public player profile — rank, peak, recent matches — comes from
                the free HenrikDev API. It needs a personal key from their Discord,
                pasted into Settings → Global search.
              </p>
              <p className="settings__copy settings__copy--muted">
                The key is stored on this machine only and sent to nothing but
                api.henrikdev.xyz. Valoradar stays read-only either way.
              </p>
              <button className="button" onClick={onOpenSettings}>
                Open settings
              </button>
            </section>
          ) : null}
        </div>
      ) : null}

      {loading && !profile ? (
        <div className="card player-skeleton">
          <span className="skeleton skeleton--title" />
          <span className="skeleton skeleton--block" />
        </div>
      ) : null}

      {profile ? (
        <>
          <ProfileHero
            model={playerHero(profile)}
            note={
              profile.source === "community"
                ? "Read from the community stats API — ranks and matches Riot does not expose locally."
                : undefined
            }
          />

          <div className="profile-grid">
            <section
              className={
                profile.rrHistory.length > 0
                  ? "card graph-card"
                  : "card graph-card graph-card--empty"
              }
            >
              <div className="card-head">
                <h2 className="card-title">Ranked rating</h2>
                <span className="card-hint">
                  {profile.rrHistory.length > 0
                    ? `last ${profile.rrHistory.length} ranked games`
                    : profile.source === "community"
                      ? "not provided by the community API"
                      : "no data"}
                </span>
              </div>
              {profile.rrHistory.length > 0 ? (
                <RrChart points={profile.rrHistory} color={profile.rankColor} />
              ) : (
                <p className="graph-empty">
                  {profile.source === "community"
                    ? "The community API reports the current and peak rank only, so there is no per-game curve to plot."
                    : "Ranked games plotted over time appear here once this player's competitive history is available."}
                </p>
              )}
            </section>
            <AgentRoll matches={profile.recentMatches} agents={profile.agents} />
            <MapRoll maps={profile.maps} title="Top maps" />
            <WeaponRoll weapons={profile.weapons} />
          </div>

          <section className="card card--wide">
            <div className="card-head">
              <h2 className="card-title">Match history</h2>
              <span className="card-hint">
                {profile.recentMatches.length} matches
                {profile.source === "community" ? " · community data" : ""}
              </span>
            </div>
            {profile.recentMatches.length === 0 ? (
              <EmptyState
                title={profile.source === "community" ? "No stored matches" : "No matches yet"}
                detail={
                  profile.source === "community"
                    ? "The community API has no stored matches for this account."
                    : "Play any mode and the result shows up here."
                }
              />
            ) : (
              <MatchTable
                matches={profile.recentMatches}
                onOpen={profile.source === "riot" ? onOpenMatch : undefined}
                showRr={profile.source !== "community"}
              />
            )}
          </section>
        </>
      ) : null}

      {!profile && !error && !loading ? (
        <EmptyState title="Nothing to show" detail={fallbackName ?? "No profile loaded."} />
      ) : null}
    </div>
  );
}
