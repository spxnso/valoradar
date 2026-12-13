import { useEffect, useState } from "react";
import { AgentIcon } from "../components/AgentIcon";
import { RankBadge } from "../components/RankBadge";
import { getPlayerProfile } from "../lib/api";
import {
  count,
  DASH,
  deltaLabel,
  percent,
  ratio,
  relativeTime,
} from "../lib/format";
import type { PlayerProfile } from "../lib/types";
import { EmptyState, MatchTable, RrChart, StatusBanner } from "./panels";

interface PlayerPageProps {
  puuid: string;
  /** Riot ID shown while the page loads (the roster already knows it). */
  fallbackName?: string;
  onBack: () => void;
}

/**
 * Another player's page — reached from a row in the current match or from the
 * Riot ID search. It reads the same endpoints as the own profile (`pd/mmr`,
 * `competitiveupdates`, `match-history` + `match-details`), so a player with no
 * public data degrades to dashes instead of an error screen.
 */
export function PlayerPage({ puuid, fallbackName, onBack }: PlayerPageProps) {
  const [profile, setProfile] = useState<PlayerProfile | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError("");
    getPlayerProfile(puuid)
      .then((next) => {
        if (cancelled) return;
        setProfile(next);
      })
      .catch((cause: unknown) => {
        if (cancelled) return;
        setError(String(cause));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [puuid, attempt]);

  const name = profile?.name
    ? `${profile.name}${profile.tag ? `#${profile.tag}` : ""}`
    : fallbackName || "Player";

  return (
    <div className="player-page">
      <button className="link player-page__back" onClick={onBack}>
        ← Back
      </button>

      {error ? (
        <div className="player-page__error">
          <StatusBanner
            tone="warn"
            title="Could not load this profile"
            detail={`${error} — Riot may not expose data for this player.`}
          />
          <button className="button" onClick={() => setAttempt((value) => value + 1)}>
            Try again
          </button>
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
          <section className="card hero hero--player">
            <div className="hero__badge">
              <RankBadge
                tier={profile.rankTier}
                icon={profile.rankIcon}
                color={profile.rankColor}
                name={profile.rankName || "Unranked"}
                size={78}
              />
            </div>
            <div className="hero__identity">
              <p className="eyebrow">
                {profile.isSelf
                  ? "YOUR PROFILE"
                  : `PLAYER · ${profile.sample} MATCHES LOADED`}
              </p>
              <h1 className="hero__name" title={name}>
                {name}
              </h1>
              <p className="hero__meta">
                <span>LEVEL {count(profile.level)}</span>
                <span className="dot-sep" />
                <span>PEAK {profile.peakName || DASH}</span>
                <span className="dot-sep" />
                <span>{profile.wins || 0} WINS THIS ACT</span>
              </p>
              <div className="hero__rr">
                <span
                  className="hero__rank-label"
                  style={{ color: profile.rankColor || "var(--vr-ink)" }}
                >
                  {profile.rankName || "Unranked"}
                </span>
                <span className="hero__rr-value">
                  {profile.rr === null ? DASH : profile.rr}
                  <span className="hero__rr-unit">RR</span>
                </span>
                {profile.rrDelta ? (
                  <span
                    className={
                      profile.rrDelta > 0
                        ? "hero__delta delta-up"
                        : "hero__delta delta-down"
                    }
                  >
                    {deltaLabel(profile.rrDelta)}
                  </span>
                ) : null}
              </div>
            </div>
            <dl className="hero__stats">
              <div>
                <dt>K/D</dt>
                <dd>{ratio(profile.kd)}</dd>
              </div>
              <div>
                <dt>Headshots</dt>
                <dd>{percent(profile.hsPct)}</dd>
              </div>
              <div>
                <dt>Win rate</dt>
                <dd>{percent(profile.winRate)}</dd>
              </div>
              <div>
                <dt>Matches</dt>
                <dd>{profile.sample || 0}</dd>
              </div>
            </dl>
            <span className="hero__stamp">
              Updated {relativeTime(profile.updatedAt) || "just now"}
            </span>
          </section>

          <section className="card graph-card">
            <div className="card-head">
              <h2 className="card-title">Ranked rating</h2>
              <span className="card-hint">
                {profile.rrHistory.length > 0
                  ? `last ${profile.rrHistory.length} ranked games`
                  : "no ranked games loaded"}
              </span>
            </div>
            <RrChart
              points={profile.rrHistory}
              color={profile.rankColor}
              hint={profile.peakName ? `Peak ${profile.peakName}` : undefined}
            />
          </section>

          <div className="player-page__grid">
            <section className="card">
              <div className="card-head">
                <h2 className="card-title">Most played agents</h2>
                <span className="card-hint">{profile.agents.length} agents</span>
              </div>
              {profile.agents.length === 0 ? (
                <EmptyState
                  title="No agent data"
                  detail="Their match history is hidden or too new for Riot to report."
                />
              ) : (
                <ul className="agent-roll__list">
                  {profile.agents.map((agent) => (
                    <li key={agent.agentId || agent.name} className="agent-roll__row">
                      <AgentIcon icon={agent.icon} name={agent.name} size={22} />
                      <span className="agent-roll__name">{agent.name || DASH}</span>
                      <span className="num">{agent.matches}</span>
                      <span className="num">{percent(agent.winRate)}</span>
                      <span className="num">{ratio(agent.kd)}</span>
                    </li>
                  ))}
                </ul>
              )}
            </section>

            <section className="card">
              <div className="card-head">
                <h2 className="card-title">Recent maps</h2>
                <span className="card-hint">{profile.maps.length} maps</span>
              </div>
              {profile.maps.length === 0 ? (
                <EmptyState
                  title="No map data"
                  detail="Maps appear once we can read a finished match."
                />
              ) : (
                <ul className="map-roll__list">
                  {profile.maps.map((map) => (
                    <li key={map.mapId || map.name} className="map-roll__row">
                      {map.splash ? (
                        <img
                          className="map-roll__splash"
                          src={map.splash}
                          alt=""
                          width={54}
                          height={30}
                          loading="lazy"
                          decoding="async"
                          onError={(event) => {
                            event.currentTarget.style.visibility = "hidden";
                          }}
                        />
                      ) : (
                        <span className="map-roll__splash map-roll__splash--empty" />
                      )}
                      <span className="map-roll__name">{map.name || DASH}</span>
                      <span className="num">{map.matches}</span>
                      <span className="num">{percent(map.winRate)}</span>
                    </li>
                  ))}
                </ul>
              )}
            </section>
          </div>

          <section className="card">
            <div className="card-head">
              <h2 className="card-title">Match history</h2>
              <span className="card-hint">
                {profile.recentMatches.length} matches
              </span>
            </div>
            {profile.recentMatches.length === 0 ? (
              <EmptyState
                title="No matches found"
                detail="Riot reports match history for this player as empty — that is common for new or private accounts."
              />
            ) : (
              <MatchTable matches={profile.recentMatches} />
            )}
          </section>
        </>
      ) : null}

      {!loading && !profile && !error ? (
        <EmptyState
          title="No public data"
          detail="This player has no ranked or match history Riot exposes to third parties."
        />
      ) : null}
    </div>
  );
}
