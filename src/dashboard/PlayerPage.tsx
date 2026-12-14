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
}

/** Human explanation per provider failure code. */
function failureText(code: string, region: string): string {
  const trimmed = code.replace(/^.*?:\s*/, "").trim();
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
            title={
              error.includes("no-key")
                ? "Global search is off"
                : error.includes("not-found")
                  ? "Account not found"
                  : "Could not load this profile"
            }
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
            <section className="card graph-card">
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
