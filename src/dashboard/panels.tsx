import { memo } from "react";
import { AgentIcon } from "../components/AgentIcon";
import { RankBadge } from "../components/RankBadge";
import { deltaLabel, percent, ratio, riotId } from "../lib/format";
import type { MatchRow, Profile, Snapshot } from "../lib/types";

interface ProfileCardProps {
  profile: Profile;
  snapshot: Snapshot;
}

/** Own profile summary: identity, rank, and the five-game aggregate. */
export const ProfileCard = memo(function ProfileCard({
  profile,
  snapshot,
}: ProfileCardProps) {
  const hasData = Boolean(profile.puuid);
  const name = hasData ? riotId(profile.name, profile.tag) : snapshot.selfName || "Not signed in";

  return (
    <section className="card profile-card">
      <div className="profile-head">
        <RankBadge
          tier={profile.rankTier}
          icon={profile.rankIcon}
          color={profile.rankColor}
          name={profile.rankName || "Unranked"}
          size={64}
        />
        <div className="profile-identity">
          <h1>{name}</h1>
          <p className="profile-meta">
            {hasData ? `Level ${profile.level || "?"}` : "waiting for the client"}
            {profile.peakName ? ` · peak ${profile.peakName}` : ""}
          </p>
        </div>
      </div>

      <div className="profile-rank">
        <span className="profile-rank-name" style={{ color: profile.rankColor }}>
          {profile.rankName || "Unranked"}
        </span>
        <span className="profile-rr">
          {profile.rr} RR
          {profile.rrDelta ? (
            <em className={profile.rrDelta > 0 ? "delta-up" : "delta-down"}>
              {deltaLabel(profile.rrDelta)}
            </em>
          ) : null}
        </span>
      </div>

      <dl className="stat-grid">
        <div>
          <dt>K/D (5)</dt>
          <dd>{ratio(profile.kd)}</dd>
        </div>
        <div>
          <dt>Win rate</dt>
          <dd>{percent(profile.winRate)}</dd>
        </div>
        <div>
          <dt>Headshots</dt>
          <dd>{percent(profile.hsPct)}</dd>
        </div>
        <div>
          <dt>Season wins</dt>
          <dd>{profile.wins}</dd>
        </div>
      </dl>

      {profile.error ? (
        <p className="notice">
          Could not refresh the profile ({profile.error}). Existing data is kept.
        </p>
      ) : null}
      {profile.refreshing ? <p className="notice subtle">Refreshing…</p> : null}
    </section>
  );
});

interface MatchListProps {
  matches: MatchRow[];
}

/** Recent match history (newest first), only re-rendered on profile refresh. */
export const MatchList = memo(function MatchList({ matches }: MatchListProps) {
  return (
    <section className="card match-card">
      <h2 className="card-title">Recent matches</h2>
      {matches.length === 0 ? (
        <p className="empty">No competitive games loaded yet.</p>
      ) : (
        <ul className="match-list">
          {matches.map((match) => (
            <li key={match.matchId} className={`match ${match.won ? "match-win" : "match-loss"}`}>
              <AgentIcon icon={match.agentIcon} name={match.agent || "?"} size={34} />
              <div className="match-main">
                <span className="match-map">{match.map || "Unknown map"}</span>
                <span className="match-sub">
                  {match.queue || "competitive"} · {match.score || "–"}
                </span>
              </div>
              <div className="match-stats">
                <span>
                  {match.kills}/{match.deaths}/{match.assists}
                </span>
                <span className="match-sub">
                  K/D {ratio(match.kd)} · HS {percent(match.hsPct)}
                </span>
              </div>
              <span className={match.rrDelta >= 0 ? "match-rr delta-up" : "match-rr delta-down"}>
                {deltaLabel(match.rrDelta)}
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
});
