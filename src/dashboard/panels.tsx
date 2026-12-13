import { memo } from "react";
import { AgentIcon } from "../components/AgentIcon";
import { RankBadge } from "../components/RankBadge";
import { Sparkline } from "../components/Sparkline";
import { deltaLabel, percent, ratio, relativeTime } from "../lib/format";
import type { MatchRow, Profile } from "../lib/types";

/* ------------------------------------------------------------------ hero */

interface HeroProps {
  profile: Profile;
  name: string;
  region: string;
  fallbackName: string;
}

/** Own profile hero: large badge, Riot ID, RR, peak and the five-game form. */
export const HeroCard = memo(function HeroCard({
  profile,
  name,
  region,
  fallbackName,
}: HeroProps) {
  const hasProfile = Boolean(profile.puuid);
  const display = hasProfile ? name : fallbackName || "Not signed in";
  const rank = profile.rankName || "Unranked";

  return (
    <section className="card hero">
      <div className="hero__badge">
        <RankBadge
          tier={profile.rankTier}
          icon={profile.rankIcon}
          color={profile.rankColor}
          name={rank}
          size={78}
        />
      </div>
      <div className="hero__identity">
        <p className="eyebrow">{region.toUpperCase()} · VALORANT</p>
        <h1 className="hero__name" title={display}>
          {display}
        </h1>
        <p className="hero__meta">
          <span>LEVEL {profile.level || "—"}</span>
          <span className="dot-sep" />
          <span>PEAK {profile.peakName || "—"}</span>
          <span className="dot-sep" />
          <span>{profile.wins || 0} WINS THIS ACT</span>
        </p>
        <div className="hero__rr">
          <span
            className="hero__rank-label"
            style={{ color: profile.rankColor || "var(--vr-ink)" }}
          >
            {rank}
          </span>
          <span className="hero__rr-value">
            {profile.rankTier || hasProfile ? profile.rr : "—"}
            <span className="hero__rr-unit">RR</span>
          </span>
          {profile.rrDelta ? (
            <span
              className={
                profile.rrDelta > 0 ? "hero__delta delta-up" : "hero__delta delta-down"
              }
            >
              {deltaLabel(profile.rrDelta)}
            </span>
          ) : null}
        </div>
      </div>
      <dl className="hero__stats">
        <div>
          <dt>K/D (5)</dt>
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
          <dd>{profile.matches.length || 0}</dd>
        </div>
      </dl>
      {profile.refreshing ? <span className="hero__hint">Refreshing…</span> : null}
      {hasProfile && profile.updatedAt ? (
        <span className="hero__stamp">
          Updated {relativeTime(profile.updatedAt)}
        </span>
      ) : null}
    </section>
  );
});

/* ------------------------------------------------------------- trends */

interface TrendProps {
  profile: Profile;
}

/** Four compact trend tiles drawn from the loaded match rows (last five). */
export const TrendTiles = memo(function TrendTiles({ profile }: TrendProps) {
  const recent = profile.matches.slice(0, 5);
  const wins = recent.filter((match) => match.won).length;
  const form = recent.length > 0 ? `${wins}W–${recent.length - wins}L` : "—";
  const rrTotal = recent.reduce((sum, match) => sum + match.rrDelta, 0);

  return (
    <section className="trends">
      <TrendTile
        label="K/D last 5"
        value={ratio(profile.kd)}
        series={recent.map((match) => ratio(match.kd))}
      />
      <TrendTile
        label="HS% last 5"
        value={percent(profile.hsPct)}
        series={recent.map((match) => percent(match.hsPct))}
      />
      <TrendTile
        label="RR last 5"
        value={recent.length > 0 ? deltaLabel(rrTotal) : "—"}
        series={recent.map((match) => deltaLabel(match.rrDelta))}
        tone={rrTotal >= 0 ? "neutral" : "loss"}
      />
      <div className="trend-tile">
        <span className="trend-tile__label">Form</span>
        <span className="trend-tile__value">{form}</span>
        <span className="trend-tile__series" aria-hidden="true">
          {recent.length === 0 ? (
            <span className="series-cell series-cell--empty">—</span>
          ) : (
            recent.map((match) => (
              <span
                key={match.matchId}
                className={match.won ? "series-cell" : "series-cell series-cell--loss"}
              >
                {match.won ? "W" : "L"}
              </span>
            ))
          )}
        </span>
      </div>
      {recent[0] ? (
        <span className="trends__stamp">
          Last result {relativeTime(recent[0].startedAt)}
        </span>
      ) : null}
    </section>
  );
});

interface TrendTileProps {
  label: string;
  value: string;
  series: string[];
  tone?: "neutral" | "loss";
}

const TrendTile = memo(function TrendTile({
  label,
  value,
  series,
  tone = "neutral",
}: TrendTileProps) {
  return (
    <div className="trend-tile">
      <span className="trend-tile__label">{label}</span>
      <span
        className={
          tone === "loss" ? "trend-tile__value delta-down" : "trend-tile__value"
        }
      >
        {value}
      </span>
      <span className="trend-tile__series" aria-hidden="true">
        {series.length === 0 ? (
          <span className="series-cell series-cell--empty">—</span>
        ) : (
          series.map((entry, index) => (
            <span
              key={index}
              className={
                index === series.length - 1
                  ? "series-cell series-cell--last"
                  : "series-cell"
              }
            >
              {entry}
            </span>
          ))
        )}
      </span>
    </div>
  );
});

/* --------------------------------------------------------------- graph */

interface RrGraphProps {
  profile: Profile;
}

/** Ranked rating over the loaded history, with the games and date span. */
export const RrGraph = memo(function RrGraph({ profile }: RrGraphProps) {
  const points = profile.rrHistory;
  const values = points.map((point) => point.rr);
  const first = points[0];
  const last = points[points.length - 1];
  const gain = values.length > 0 ? values[values.length - 1] - values[0] : 0;
  const high = values.length > 0 ? Math.max(...values) : 0;
  const low = values.length > 0 ? Math.min(...values) : 0;

  return (
    <section className="card graph-card">
      <div className="card-head">
        <h2 className="card-title">Ranked rating</h2>
        <span className="card-hint">
          {points.length > 0 ? `last ${points.length} games` : "no data"}
          {gain !== 0 ? ` · ${gain > 0 ? "+" : ""}${gain} RR` : ""}
        </span>
      </div>
      <div className="graph-body">
        <Sparkline values={values} color={profile.rankColor || "var(--vr-ink)"} />
        {values.length > 1 ? (
          <div className="graph-axis" aria-hidden="true">
            {[0.25, 0.5, 0.75].map((ratio) => (
              <span key={ratio} style={{ top: `${ratio * 100}%` }}>
                {Math.round(high - (high - low) * ratio)}
              </span>
            ))}
          </div>
        ) : null}
      </div>
      <div className="graph-foot">
        <span>{first ? relativeTime(first.at) : "—"}</span>
        <span className="graph-foot__rule" aria-hidden="true" />
        <span>{last ? relativeTime(last.at) : "—"}</span>
      </div>
    </section>
  );
});

/* ---------------------------------------------------------- recent form */

interface RecentProps {
  matches: MatchRow[];
  onSeeAll: () => void;
}

/** Last five results as one dense block: outcome, map, K/D, RR. */
export const RecentForm = memo(function RecentForm({ matches, onSeeAll }: RecentProps) {
  const recent = matches.slice(0, 5);
  return (
    <section className="card recent">
      <div className="card-head">
        <h2 className="card-title">Recent form</h2>
        <button className="link" onClick={onSeeAll}>
          All matches →
        </button>
      </div>
      {recent.length === 0 ? (
        <EmptyState
          title="Nothing played yet"
          detail="Your last five competitive results land here."
        />
      ) : (
        <ul className="recent__list">
          {recent.map((match) => (
            <li
              key={match.matchId}
              className={match.won ? "recent__row recent__row--win" : "recent__row"}
            >
              <span className="outcome">
                {match.won ? "WIN" : "LOSS"}
              </span>
              <AgentIcon icon={match.agentIcon} name={match.agent || "?"} size={22} />
              <span className="recent__map">{match.map || "Unknown"}</span>
              <span className="recent__score">{match.score || "–"}</span>
              <span className="recent__kd">
                {ratio(match.kd)}
                <span className="recent__unit">K/D</span>
              </span>
              <span
                className={
                  match.rrDelta >= 0 ? "recent__rr delta-up" : "recent__rr delta-down"
                }
              >
                {deltaLabel(match.rrDelta)}
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
});

/* ------------------------------------------------------------ match list */

interface MatchTableProps {
  matches: MatchRow[];
  compact?: boolean;
}

/** Dense match table: one line per game, columns fixed so scans are vertical. */
export const MatchTable = memo(function MatchTable({
  matches,
  compact = false,
}: MatchTableProps) {
  return (
    <div className={compact ? "table table--compact" : "table"}>
      <div className="table__head" aria-hidden="true">
        <span>Result</span>
        <span>Map</span>
        <span className="table__agent">Agent</span>
        <span className="num col-score">Score</span>
        <span className="num col-kda">K/D/A</span>
        <span className="num">K/D</span>
        <span className="num col-hs">HS%</span>
        <span className="num">RR</span>
      </div>
      <ul className="table__body">
        {matches.map((match) => (
          <li
            key={match.matchId}
            className={match.won ? "table__row table__row--win" : "table__row"}
          >
            <span className="outcome">{match.won ? "WIN" : "LOSS"}</span>
            <span className="table__map">
              {match.map || "Unknown map"}
              <span className="table__queue">{match.queue || "competitive"}</span>
            </span>
            <span className="table__agent">
              <AgentIcon icon={match.agentIcon} name={match.agent || "?"} size={22} />
              <span className="table__agent-name">{match.agent || "—"}</span>
            </span>
            <span className="num col-score">{match.score || "–"}</span>
            <span className="num col-kda">
              {match.kills}/{match.deaths}/{match.assists}
            </span>
            <span className="num">{ratio(match.kd)}</span>
            <span className="num col-hs">{percent(match.hsPct)}</span>
            <span
              className={
                match.rrDelta >= 0
                  ? "num table__rr delta-up"
                  : "num table__rr delta-down"
              }
            >
              {deltaLabel(match.rrDelta)}
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
});

/* ---------------------------------------------------------- match summary */

interface SummaryProps {
  matches: MatchRow[];
}

/**
 * One-line aggregate for the loaded history. Everything is derived from rows
 * already in memory: no extra request, no second source of truth.
 */
export const MatchSummary = memo(function MatchSummary({ matches }: SummaryProps) {
  const games = matches.length;
  const wins = matches.filter((match) => match.won).length;
  const kd = games > 0 ? matches.reduce((sum, match) => sum + match.kd, 0) / games : 0;
  const hs =
    games > 0 ? matches.reduce((sum, match) => sum + match.hsPct, 0) / games : 0;
  const rr = matches.reduce((sum, match) => sum + match.rrDelta, 0);

  return (
    <section className="card summary">
      <div className="summary__cell">
        <span className="summary__label">Games</span>
        <span className="summary__value">{games || "—"}</span>
      </div>
      <div className="summary__cell">
        <span className="summary__label">Record</span>
        <span className="summary__value">
          {games > 0 ? `${wins}W–${games - wins}L` : "—"}
        </span>
      </div>
      <div className="summary__cell">
        <span className="summary__label">Avg K/D</span>
        <span className="summary__value">{games > 0 ? ratio(kd) : "—"}</span>
      </div>
      <div className="summary__cell">
        <span className="summary__label">Avg HS%</span>
        <span className="summary__value">{games > 0 ? percent(hs) : "—"}</span>
      </div>
      <div className="summary__cell">
        <span className="summary__label">RR net</span>
        <span
          className={
            rr >= 0 ? "summary__value delta-up" : "summary__value delta-down"
          }
        >
          {games > 0 ? deltaLabel(rr) : "—"}
        </span>
      </div>
    </section>
  );
});

/* ------------------------------------------------------------ agent roll */

interface AgentRow {
  agent: string;
  icon: string;
  games: number;
  wins: number;
  kd: number;
  hs: number;
}

/**
 * Per-agent breakdown for the loaded history, sorted by games played. Built in
 * one pass over the same match rows the table renders.
 */
export const AgentRoll = memo(function AgentRoll({ matches }: SummaryProps) {
  const rows = new Map<string, AgentRow>();
  for (const match of matches) {
    const key = match.agent || "Unknown";
    const current = rows.get(key) ?? {
      agent: key,
      icon: match.agentIcon,
      games: 0,
      wins: 0,
      kd: 0,
      hs: 0,
    };
    current.games += 1;
    current.wins += match.won ? 1 : 0;
    current.kd += match.kd;
    current.hs += match.hsPct;
    if (!current.icon && match.agentIcon) current.icon = match.agentIcon;
    rows.set(key, current);
  }
  const list = [...rows.values()]
    .map((row) => ({
      ...row,
      kd: row.games > 0 ? row.kd / row.games : 0,
      hs: row.games > 0 ? row.hs / row.games : 0,
    }))
    .sort((a, b) => b.games - a.games || a.agent.localeCompare(b.agent))
    .slice(0, 6);

  if (list.length === 0) {
    return (
      <section className="card agent-roll">
        <h2 className="card-title">Agents</h2>
        <EmptyState
          title="No agents yet"
          detail="Every agent you play shows up here with its record."
        />
      </section>
    );
  }

  return (
    <section className="card agent-roll">
      <h2 className="card-title">Agents</h2>
      <div className="agent-roll__head" aria-hidden="true">
        <span className="agent-roll__spacer" />
        <span>Agent</span>
        <span className="num">Games</span>
        <span className="num">Win%</span>
        <span className="num">K/D</span>
      </div>
      <ul className="agent-roll__list">
        {list.map((row) => (
          <li key={row.agent} className="agent-roll__row">
            <AgentIcon icon={row.icon} name={row.agent} size={22} />
            <span className="agent-roll__name">{row.agent}</span>
            <span className="num">{row.games}</span>
            <span className="num">{percent((row.wins / row.games) * 100)}</span>
            <span className="num">{ratio(row.kd)}</span>
          </li>
        ))}
      </ul>
    </section>
  );
});

/* --------------------------------------------------------------- states */
interface EmptyStateProps {
  title: string;
  detail: string;
}

export const EmptyState = memo(function EmptyState({ title, detail }: EmptyStateProps) {
  return (
    <div className="empty-state">
      <span className="empty-state__mark" aria-hidden="true" />
      <p className="empty-state__title">{title}</p>
      <p className="empty-state__detail">{detail}</p>
    </div>
  );
});

interface BannerProps {
  tone: "info" | "warn";
  title: string;
  detail: string;
}

/** Inline status strip for the states that used to be silent dashes. */
export const StatusBanner = memo(function StatusBanner({
  tone,
  title,
  detail,
}: BannerProps) {
  return (
    <div className={`banner banner--${tone}`} role="status">
      <span className="banner__mark" aria-hidden="true" />
      <span className="banner__title">{title}</span>
      <span className="banner__detail">{detail}</span>
    </div>
  );
});
