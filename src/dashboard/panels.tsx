import { memo, useMemo } from "react";
import { AgentIcon } from "../components/AgentIcon";
import { RankBadge } from "../components/RankBadge";
import { Sparkline } from "../components/Sparkline";
import { mapArt, mapLabel, useGameData, weaponOf } from "../lib/gamedata";
import type { GameData } from "../lib/types";
import {
  count,
  DASH,
  deltaLabel,
  matchDate,
  outcomeLabel,
  percent,
  ratio,
  relativeTime,
} from "../lib/format";
import type {
  AgentStat,
  MapStat,
  MatchRow,
  ModeInfo,
  PlayerView,
  Profile,
  RrPoint,
  WeaponStat,
} from "../lib/types";

/* ------------------------------------------------------------- trends */

interface TrendProps {
  profile: Profile;
}

/** Four compact trend tiles drawn from the loaded match rows (last five). */
export const TrendTiles = memo(function TrendTiles({ profile }: TrendProps) {
  const recent = profile.matches.slice(0, 5);
  const wins = recent.filter((match) => match.outcome === "win").length;
  const losses = recent.filter((match) => match.outcome === "loss").length;
  // Modes without a win/loss (deathmatch, arena) contribute no result: counting
  // them as losses printed "0W–5L" for five undecided games.
  const form = wins + losses > 0 ? `${wins}W–${losses}L` : DASH;
  const rrTotal = recent.reduce((sum, match) => sum + (match.rrDelta ?? 0), 0);
  const rrKnown = recent.some((match) => match.rrDelta !== null);
  // The tile values are pooled over exactly the five rows underneath them, so
  // the headline never disagrees with the series it labels.
  const kills = recent.reduce((sum, match) => sum + match.kills, 0);
  const deaths = recent.reduce((sum, match) => sum + match.deaths, 0);
  const kd = recent.length === 0 ? null : deaths > 0 ? kills / deaths : kills;
  const shotRows = recent.filter((match) => match.hsPct !== null);
  const hs =
    shotRows.length === 0
      ? null
      : shotRows.reduce((sum, match) => sum + (match.hsPct ?? 0), 0) /
        shotRows.length;

  return (
    <section className="trends">
      <TrendTile
        label="K/D last 5"
        value={ratio(kd)}
        series={recent.map((match) => ratio(match.kd))}
      />
      <TrendTile
        label="HS% last 5"
        value={percent(hs)}
        series={recent.map((match) => percent(match.hsPct))}
      />
      <TrendTile
        label="RR last 5"
        value={rrKnown ? deltaLabel(rrTotal) || "0" : DASH}
        series={recent.map((match) => deltaLabel(match.rrDelta) || DASH)}
        tone={rrTotal >= 0 ? "neutral" : "loss"}
      />
      <div className="trend-tile">
        <span className="trend-tile__label">Form</span>
        <span className="trend-tile__value">{form}</span>
        <span className="trend-tile__series" aria-hidden="true">
          {recent.length === 0 ? (
            <span className="series-cell series-cell--empty">{DASH}</span>
          ) : (
            recent.map((match) => (
              <span
                key={match.matchId}
                className={
                  match.outcome === "win"
                    ? "series-cell"
                    : match.outcome === "loss"
                      ? "series-cell series-cell--loss"
                      : "series-cell series-cell--empty"
                }
              >
                {match.outcome === "win" ? "W" : match.outcome === "loss" ? "L" : DASH}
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
          <span className="series-cell series-cell--empty">{DASH}</span>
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

interface RrChartProps {
  points: RrPoint[];
  color: string;
  /** Small hint on the right of the header. */
  hint?: string;
}

/** Ranked rating over the loaded history, with the games and date span. */
export const RrChart = memo(function RrChart({
  points,
  color,
  hint,
}: RrChartProps) {
  const values = points.map((point) => point.rr);
  const first = points[0];
  const last = points[points.length - 1];
  const high = values.length > 0 ? Math.max(...values) : 0;
  const low = values.length > 0 ? Math.min(...values) : 0;

  return (
    <>
      <div className="graph-body">
        <Sparkline values={values} color={color || "var(--vr-ink)"} />
        {values.length > 1 ? (
          <div className="graph-axis" aria-hidden="true">
            {[0.25, 0.5, 0.75].map((ratioStep) => (
              <span key={ratioStep} style={{ top: `${ratioStep * 100}%` }}>
                {Math.round(high - (high - low) * ratioStep)}
              </span>
            ))}
          </div>
        ) : null}
      </div>
      <div className="graph-foot">
        <span>{first ? relativeTime(first.at) : DASH}</span>
        <span className="graph-foot__rule" aria-hidden="true" />
        <span>{last ? relativeTime(last.at) : DASH}</span>
        {hint ? <span className="graph-foot__hint">{hint}</span> : null}
      </div>
    </>
  );
});

interface RrGraphProps {
  profile: Profile;
}

/** The own-profile card wrapper around [`RrChart`]. */
export const RrGraph = memo(function RrGraph({ profile }: RrGraphProps) {
  const points = profile.rrHistory;
  const values = points.map((point) => point.rr);
  const gain = values.length > 0 ? values[values.length - 1] - values[0] : 0;

  return (
    <section className="card graph-card">
      <div className="card-head">
        <h2 className="card-title">Ranked rating</h2>
        <span className="card-hint">
          {points.length > 0 ? `last ${points.length} ranked games` : "no data"}
          {gain !== 0 ? (
            <span className={gain > 0 ? "delta-up" : "delta-down"}>
              {` · ${gain > 0 ? "+" : ""}${gain} RR`}
            </span>
          ) : null}
        </span>
      </div>
      <RrChart points={points} color={profile.rankColor} />
    </section>
  );
});

/* ---------------------------------------------------------- recent form */

interface RecentProps {
  matches: MatchRow[];
  onSeeAll: () => void;
}

/** Last five results as one dense block: outcome, map, K/D, RR. */
export const RecentForm = memo(function RecentForm({
  matches,
  onSeeAll,
}: RecentProps) {
  const data = useGameData();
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
          detail="Your last five results land here, whatever the mode."
        />
      ) : (
        <ul className="recent__list">
          {recent.map((match) => (
            <li
              key={match.matchId}
              className={
                match.outcome === "win"
                  ? "recent__row recent__row--win"
                  : match.outcome === "loss"
                    ? "recent__row recent__row--loss"
                    : "recent__row"
              }
            >
              <span className="outcome">{outcomeLabel(match.outcome)}</span>
              <AgentIcon icon={match.agentIcon} name={match.agent || "?"} size={22} />
              <span className="recent__map">
                {mapLabel(data, match.mapId, match.map) || DASH}
                <span className="recent__mode">{match.mode || match.queue}</span>
              </span>
              <span className="recent__score">{match.score || DASH}</span>
              <span className="recent__kd">
                {ratio(match.kd)}
                <span className="recent__unit">K/D</span>
              </span>
              <span
                className={
                  match.rrDelta === null
                    ? "recent__rr"
                    : match.rrDelta >= 0
                      ? "recent__rr delta-up"
                      : "recent__rr delta-down"
                }
              >
                {match.rrDelta === null ? DASH : deltaLabel(match.rrDelta)}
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
  /** Opens the match page. Omitted for sources with no local detail. */
  onOpen?: (matchId: string) => void;
  /** Community data carries no RR deltas: the column is dropped, not dashed. */
  showRr?: boolean;
}

/** Dense match table: one line per game, columns fixed so scans are vertical. */
export const MatchTable = memo(function MatchTable({
  matches,
  compact = false,
  onOpen,
  showRr = true,
}: MatchTableProps) {
  const data = useGameData();
  const className = [compact ? "table table--compact" : "table", showRr ? "" : "table--no-rr"]
    .filter(Boolean)
    .join(" ");
  return (
    <div className={className}>
      <div className="table__head" aria-hidden="true">
        <span>Result</span>
        <span>Map</span>
        <span className="table__agent">Agent</span>
        <span className="num col-score">Score</span>
        <span className="num col-kda">K/D/A</span>
        <span className="num">K/D</span>
        <span className="num col-hs">HS%</span>
        {showRr ? <span className="num">RR</span> : null}
      </div>
      <ul className="table__body">
        {matches.map((match) => (
          <li
            key={match.matchId}
            className={
              (match.outcome === "win"
                ? "table__row table__row--win"
                : match.outcome === "loss"
                  ? "table__row table__row--loss"
                  : "table__row") + (onOpen ? " table__row--open" : "")
            }
            role={onOpen ? "button" : undefined}
            tabIndex={onOpen ? 0 : undefined}
            onClick={onOpen ? () => onOpen(match.matchId) : undefined}
            onKeyDown={
              onOpen
                ? (event) => {
                    if (event.key === "Enter" || event.key === " ") {
                      event.preventDefault();
                      onOpen(match.matchId);
                    }
                  }
                : undefined
            }
          >
            <span className="outcome-cell">
              <span className="outcome">{outcomeLabel(match.outcome)}</span>
              <span className="table__when">{matchDate(match.startedAt)}</span>
            </span>
            <span className="table__map">
              {mapLabel(data, match.mapId, match.map) || (
                <span className="is-muted">{DASH}</span>
              )}
              <span className="table__queue">{match.mode || match.queue}</span>
            </span>
            <span className="table__agent">
              <AgentIcon icon={match.agentIcon} name={match.agent || "?"} size={22} />
              <span className="table__agent-name">{match.agent || DASH}</span>
            </span>
            <span className="num col-score">{match.score || DASH}</span>
            <span className="num col-kda">
              {match.kills}/{match.deaths}/{match.assists}
            </span>
            <span className="num">{ratio(match.kd)}</span>
            <span className="num col-hs">{percent(match.hsPct)}</span>
            {showRr ? (
              <span
                className={
                  match.rrDelta === null
                    ? "num table__rr"
                    : match.rrDelta >= 0
                      ? "num table__rr delta-up"
                      : "num table__rr delta-down"
                }
              >
                {match.rrDelta === null ? DASH : deltaLabel(match.rrDelta)}
              </span>
            ) : null}
          </li>
        ))}
      </ul>
    </div>
  );
});

/* ---------------------------------------------------------- match filters */

/** One narrow-or-nothing choice per facet; `all` means unfiltered. */
export interface MatchFilter {
  outcome: "all" | "win" | "loss";
  mode: string;
  map: string;
  agent: string;
}

export const NO_MATCH_FILTER: MatchFilter = {
  outcome: "all",
  mode: "all",
  map: "all",
  agent: "all",
};

/** True when any facet narrows the list. */
export function matchFilterActive(filter: MatchFilter): boolean {
  return (
    filter.outcome !== "all" ||
    filter.mode !== "all" ||
    filter.map !== "all" ||
    filter.agent !== "all"
  );
}

/**
 * Rows of the loaded history that fit the filter. Pure in-memory derivation
 * over rows already loaded — no extra request, no second source of truth.
 * Map facets compare the same display label the table renders.
 */
export function filterMatches(
  matches: MatchRow[],
  filter: MatchFilter,
  data: GameData,
): MatchRow[] {
  if (!matchFilterActive(filter)) return matches;
  return matches.filter((match) => {
    if (filter.outcome !== "all" && match.outcome !== filter.outcome) return false;
    if (filter.mode !== "all" && (match.mode || match.queue) !== filter.mode) return false;
    if (filter.map !== "all" && mapLabel(data, match.mapId, match.map) !== filter.map) {
      return false;
    }
    if (filter.agent !== "all" && match.agent !== filter.agent) return false;
    return true;
  });
}

/** Sorted unique non-empty values, so facet options never duplicate. */
function distinct(values: string[]): string[] {
  return [...new Set(values.filter((value) => value.trim() !== ""))].sort((a, b) =>
    a.localeCompare(b),
  );
}

interface MatchFiltersProps {
  /** Full loaded history — the facet options come from it. */
  matches: MatchRow[];
  filter: MatchFilter;
  /** Rows left after filtering, for the count readout. */
  shown: number;
  onChange: (filter: MatchFilter) => void;
}

/**
 * Filter bar for the matches tab: result, mode, map and agent facets over the
 * loaded history. A chosen value stays selectable even when a refresh drops
 * it from the options, so the control never glitches to blank.
 */
export const MatchFilters = memo(function MatchFilters({
  matches,
  filter,
  shown,
  onChange,
}: MatchFiltersProps) {
  const data = useGameData();
  const modes = useMemo(() => distinct(matches.map((m) => m.mode || m.queue)), [matches]);
  const maps = useMemo(
    () => distinct(matches.map((m) => mapLabel(data, m.mapId, m.map))),
    [matches, data],
  );
  const agents = useMemo(() => distinct(matches.map((m) => m.agent)), [matches]);

  /** Options plus the current value when a refresh dropped it. */
  const options = (values: string[], current: string): string[] =>
    current !== "all" && !values.includes(current)
      ? [...values, current].sort((a, b) => a.localeCompare(b))
      : values;

  const set = (patch: Partial<MatchFilter>) => onChange({ ...filter, ...patch });
  const active = matchFilterActive(filter);

  return (
    <div className="match-filters" role="group" aria-label="Match filters">
      <label className="match-filters__field">
        <span className="match-filters__label">Result</span>
        <span className="match-filters__select">
          <select
            value={filter.outcome}
            onChange={(event) =>
              set({ outcome: event.target.value as MatchFilter["outcome"] })
            }
          >
            <option value="all">All</option>
            <option value="win">Wins</option>
            <option value="loss">Losses</option>
          </select>
        </span>
      </label>
      <label className="match-filters__field">
        <span className="match-filters__label">Mode</span>
        <span className="match-filters__select">
          <select
            value={filter.mode}
            onChange={(event) => set({ mode: event.target.value })}
          >
            <option value="all">All modes</option>
            {options(modes, filter.mode).map((mode) => (
              <option key={mode} value={mode}>
                {mode}
              </option>
            ))}
          </select>
        </span>
      </label>
      <label className="match-filters__field">
        <span className="match-filters__label">Map</span>
        <span className="match-filters__select">
          <select
            value={filter.map}
            onChange={(event) => set({ map: event.target.value })}
          >
            <option value="all">All maps</option>
            {options(maps, filter.map).map((map) => (
              <option key={map} value={map}>
                {map}
              </option>
            ))}
          </select>
        </span>
      </label>
      <label className="match-filters__field">
        <span className="match-filters__label">Agent</span>
        <span className="match-filters__select">
          <select
            value={filter.agent}
            onChange={(event) => set({ agent: event.target.value })}
          >
            <option value="all">All agents</option>
            {options(agents, filter.agent).map((agent) => (
              <option key={agent} value={agent}>
                {agent}
              </option>
            ))}
          </select>
        </span>
      </label>
      <span className="match-filters__count">
        {shown} of {matches.length}
      </span>
      {active ? (
        <button className="link" onClick={() => onChange(NO_MATCH_FILTER)}>
          Reset
        </button>
      ) : null}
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
  const wins = matches.filter((match) => match.outcome === "win").length;
  const losses = matches.filter((match) => match.outcome === "loss").length;
  const kd =
    games > 0
      ? matches.reduce((sum, match) => sum + match.kd, 0) / games
      : null;
  const hsRows = matches.filter((match) => match.hsPct !== null);
  const hs =
    hsRows.length > 0
      ? hsRows.reduce((sum, match) => sum + (match.hsPct ?? 0), 0) / hsRows.length
      : null;
  const rrKnown = matches.filter((match) => match.rrDelta !== null);
  const rr = rrKnown.reduce((sum, match) => sum + (match.rrDelta ?? 0), 0);

  return (
    <section className="card summary">
      <div className="summary__cell">
        <span className="summary__label">Games</span>
        <span className="summary__value">{games || DASH}</span>
      </div>
      <div className="summary__cell">
        <span className="summary__label">Record</span>
        <span className="summary__value">
          {games > 0 ? `${wins}W–${losses}L` : DASH}
        </span>
      </div>
      <div className="summary__cell">
        <span className="summary__label">Avg K/D</span>
        <span className="summary__value">{ratio(kd)}</span>
      </div>
      <div className="summary__cell">
        <span className="summary__label">Avg HS%</span>
        <span className="summary__value">{percent(hs)}</span>
      </div>
      <div className="summary__cell">
        <span className="summary__label">RR net</span>
        <span
          className={
            rr >= 0 ? "summary__value delta-up" : "summary__value delta-down"
          }
        >
          {rrKnown.length > 0 ? deltaLabel(rr) || "0" : DASH}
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
export const AgentRoll = memo(function AgentRoll({
  matches,
  agents,
}: SummaryProps & { agents?: AgentStat[] }) {
  const rows = new Map<string, AgentRow & { hsRows: number }>();
  for (const match of matches) {
    const key = match.agent || "Unknown";
    const current = rows.get(key) ?? {
      agent: key,
      icon: match.agentIcon,
      games: 0,
      wins: 0,
      kd: 0,
      hs: 0,
      hsRows: 0,
    };
    current.games += 1;
    current.wins += match.outcome === "win" ? 1 : 0;
    current.kd += match.kd;
    // HS% averages over the rows that have shot data, never over dashes.
    if (match.hsPct !== null) {
      current.hs += match.hsPct;
      current.hsRows += 1;
    }
    if (!current.icon && match.agentIcon) current.icon = match.agentIcon;
    rows.set(key, current);
  }
  // Rust computes the roll-up over the whole stored history, which is richer
  // than the rows on screen; the local pass is the fallback for a profile from
  // the community API (no stored matches behind it).
  const fromHistory = (agents ?? []).map((entry) => ({
    agent: entry.name || "Unknown",
    icon: entry.icon,
    games: entry.matches,
    wins: Math.round((((entry.winRate ?? 0) / 100) * entry.matches) | 0),
    kd: entry.kd ?? 0,
    hs: entry.hsPct ?? 0,
  }));
  const list = (fromHistory.length > 0
    ? fromHistory
    : [...rows.values()].map((row) => ({
        ...row,
        kd: row.games > 0 ? row.kd / row.games : 0,
        hs: row.hsRows > 0 ? row.hs / row.hsRows : 0,
      }))
  )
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

/* ---------------------------------------------------------- map roll-up */

/**
 * Derives the map breakdown from rows already in memory, so the matches tab
 * needs no extra request and no second source of truth.
 */
export function rollMaps(matches: MatchRow[], data?: GameData): MapStat[] {
  const rows = new Map<string, MapStat & { wins: number; played: number }>();
  for (const match of matches) {
    const key = match.mapId || match.map || "unknown";
    const current = rows.get(key) ?? {
      mapId: match.mapId,
      name: data ? mapLabel(data, match.mapId, match.map) : match.map,
      splash: data ? mapArt(data, match.mapId, match.mapSplash) : match.mapSplash,
      matches: 0,
      winRate: null,
      wins: 0,
      played: 0,
    };
    current.matches += 1;
    if (match.outcome !== "none") {
      current.played += 1;
      current.wins += match.outcome === "win" ? 1 : 0;
    }
    if (!current.splash && match.mapSplash) current.splash = match.mapSplash;
    if (!current.name && match.map) current.name = match.map;
    rows.set(key, current);
  }
  return [...rows.values()]
    .map(({ wins, played, ...row }) => ({
      ...row,
      winRate: played > 0 ? (wins / played) * 100 : null,
    }))
    .sort((a, b) => b.matches - a.matches || a.name.localeCompare(b.name));
}

/**
 * Per-weapon kill roll-up over the given rows, so the weapon card can follow
 * the dashboard filters. Weapon ids resolve through `gamedata` like every
 * other id; rows without weapon data (community API) simply contribute
 * nothing. Mirrors the Rust roll-up: kills summed, share of all kills, sorted
 * by kills.
 */
export function rollWeapons(matches: MatchRow[], data?: GameData): WeaponStat[] {
  const totals = new Map<string, number>();
  for (const match of matches) {
    for (const [weaponId, kills] of Object.entries(match.weapons ?? {})) {
      totals.set(weaponId, (totals.get(weaponId) ?? 0) + kills);
    }
  }
  const all = [...totals.values()].reduce((sum, kills) => sum + kills, 0);
  return [...totals.entries()]
    .map(([weaponId, kills]) => {
      const weapon = data ? weaponOf(data, weaponId) : null;
      return {
        weaponId,
        name: weapon?.name ?? "",
        icon: weapon?.icon ?? "",
        kills,
        share: all > 0 ? Math.round((kills / all) * 1000) / 10 : 0,
      };
    })
    .filter((weapon) => weapon.name !== "")
    .sort((a, b) => b.kills - a.kills || a.name.localeCompare(b.name));
}

/* ------------------------------------------------------------ live match */

interface LiveProps {
  players: PlayerView[];
  mode: ModeInfo;
  onSelect: (puuid: string) => void;
  /** True while stats are still arriving. */
  fetching: number;
  /** True while a lobby exists but the payload has not landed yet. */
  inGame: boolean;
}

/**
 * Current match: the same ten players the overlay shows, but clickable.
 *
 * The overlay stays click-through by design, so this page is the way into a
 * player's profile during a game. Party markers come from `partyId` (only the
 * core-game payload exposes it).
 */
export const LiveRoster = memo(function LiveRoster({
  players,
  mode,
  onSelect,
  fetching,
  inGame,
}: LiveProps) {
  const teamBased = mode.teamBased;
  const allies = teamBased ? players.filter((player) => player.ally) : players;
  const enemies = teamBased ? players.filter((player) => !player.ally) : [];

  if (players.length === 0) {
    return inGame ? (
      <EmptyState
        title="Waiting for the lobby"
        detail="VALORANT has not handed over the players yet. This fills in on the next poll."
      />
    ) : (
      <EmptyState
        title="No match right now"
        detail="Start a game and the ten players appear here during agent select."
      />
    );
  }

  return (
    <div className="live">
      <div className="live__head">
        <h2 className="card-title">{mode.name}</h2>
        <span className="card-hint">
          {players.length} players
          {fetching > 0 ? ` · loading ${fetching}` : ""}
        </span>
      </div>
      <div className="live__cols" aria-hidden="true">
        <span />
        <span>Player</span>
        <span>Agent</span>
        <span className="num">{mode.ranked ? "RR" : "Level"}</span>
        <span className="num">K/D</span>
        <span className="num">WR</span>
        <span className="num">HS</span>
      </div>
      <ul className="live__rows">
        {allies.map((player) => (
          <LiveRow
            key={player.puuid}
            player={player}
            ranked={mode.ranked}
            onSelect={onSelect}
          />
        ))}
      </ul>
      {teamBased ? (
        <>
          <div className="live__split">
            <span>Opponents</span>
          </div>
          <ul className="live__rows">
            {enemies.map((player) => (
              <LiveRow
                key={player.puuid}
                player={player}
                ranked={mode.ranked}
                onSelect={onSelect}
              />
            ))}
          </ul>
        </>
      ) : null}
    </div>
  );
});

interface LiveRowProps {
  player: PlayerView;
  ranked: boolean;
  onSelect: (puuid: string) => void;
}

const LiveRow = memo(function LiveRow({ player, ranked, onSelect }: LiveRowProps) {
  // Riot hides an incognito player's ID, never the agent they locked: the agent
  // name stands in for the name cell, marked so it does not read as a duplicate
  // of the agent column.
  const hiddenId = player.incognito && !player.name;
  const name = player.name || (hiddenId ? player.agent : "") || "Unknown";
  return (
    <li>
      <button
        className={`live__row${player.isSelf ? " live__row--self" : ""}`}
        onClick={() => onSelect(player.puuid)}
        title={`Open ${name}'s profile`}
      >
        <AgentIcon icon={player.agentIcon} name={player.agent || "?"} size={24} />
        <span className="live__name">
          <span className={hiddenId ? "live__name--hidden" : undefined}>{name}</span>
          {player.tag ? <span className="live__tag">#{player.tag}</span> : null}
          {/* A tier is a property of the player, not of the queue: the badge
              rides beside the Riot ID in every mode, the way the client pairs
              the rank icon with a name and the way the overlay shows it. */}
          {player.rankTier > 0 ? (
            <RankBadge
              tier={player.rankTier}
              icon={player.rankIcon}
              color={player.rankColor}
              name={player.rankName}
              size={16}
            />
          ) : null}
          {hiddenId ? (
            <span className="party" title="Riot hides this player's Riot ID">
              INC
            </span>
          ) : null}
          {player.partyId && !player.isSelf ? (
            <span className="party" title="Partied with someone in this lobby">
              PARTY
            </span>
          ) : null}
          {player.isSelf ? <span className="party party--self">YOU</span> : null}
        </span>
        <span className="live__agent">{player.agent || DASH}</span>
        {ranked ? (
          // The badge moved beside the name (every mode); the ranked column
          // keeps the RR number, dashed when Riot reports none.
          <span className="live__rank">
            <span className="live__rr">
              {player.rr === null ? DASH : `${player.rr} RR`}
            </span>
          </span>
        ) : (
          // Without a ladder the cell shows the account level: the column keeps
          // its footprint and still carries a fact.
          <span className="num live__level">{count(player.level)}</span>
        )}
        <span className="num">{ratio(player.kd)}</span>
        <span className="num">{percent(player.winRate)}</span>
        <span className="num">{percent(player.hsPct)}</span>
      </button>
    </li>
  );
});

/* ------------------------------------------------------------ map roll-up */

interface MapRollProps {
  maps: { mapId: string; name: string; splash: string; matches: number; winRate: number | null }[];
  title?: string;
}

/** Recent maps: splash thumb, games and win rate. */
export const MapRoll = memo(function MapRoll({ maps, title = "Maps" }: MapRollProps) {
  // The roll-up can come from Rust (`profile.maps`, splash may be empty on an
  // older cache) or from the loaded history; both resolve through the same
  // lookup so the thumbnails and names never disagree.
  const data = useGameData();
  if (maps.length === 0) {
    return (
      <section className="card map-roll">
        <h2 className="card-title">{title}</h2>
        <EmptyState
          title="No maps yet"
          detail="Maps load with your recent matches."
        />
      </section>
    );
  }
  return (
    <section className="card map-roll">
      <h2 className="card-title">{title}</h2>
      <div className="map-roll__row map-roll__row--head" aria-hidden="true">
        <span />
        <span>Map</span>
        <span className="num">Games</span>
        <span className="num">Win%</span>
      </div>
      <ul className="map-roll__list">
        {maps.slice(0, 6).map((map) => {
          const art = mapArt(data, map.mapId, map.splash);
          const label = mapLabel(data, map.mapId, map.name);
          return (
            <li key={map.mapId || label} className="map-roll__row">
              {art ? (
                <img
                  className="map-roll__splash"
                  src={art}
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
              <span className="map-roll__name">{label || DASH}</span>
              <span className="num">{map.matches}</span>
              <span className="num">{percent(map.winRate)}</span>
            </li>
          );
        })}
      </ul>
    </section>
  );
});

/* ---------------------------------------------------------- weapon roll-up */

interface WeaponRollProps {
  weapons: WeaponStat[];
}

/** Deadliest weapons: icon, name, kills and the share of all kills. */
export const WeaponRoll = memo(function WeaponRoll({ weapons }: WeaponRollProps) {
  if (weapons.length === 0) {
    return (
      <section className="card weapon-roll">
        <h2 className="card-title">Weapons</h2>
        <EmptyState
          title="No weapon data"
          detail="Kills per weapon come from the round-by-round match payload."
        />
      </section>
    );
  }
  return (
    <section className="card weapon-roll">
      <h2 className="card-title">Weapons</h2>
      <div className="weapon-roll__row weapon-roll__row--head" aria-hidden="true">
        <span />
        <span>Weapon</span>
        <span className="num">Kills</span>
        <span className="num">Share</span>
      </div>
      <ul className="weapon-roll__list">
        {weapons.slice(0, 5).map((weapon) => (
          <li key={weapon.weaponId} className="weapon-roll__row">
            {weapon.icon ? (
              <img
                className="weapon-roll__icon"
                src={weapon.icon}
                alt=""
                width={44}
                height={20}
                loading="lazy"
                decoding="async"
                onError={(event) => {
                  event.currentTarget.style.visibility = "hidden";
                }}
              />
            ) : (
              <span className="weapon-roll__icon weapon-roll__icon--empty" />
            )}
            <span className="weapon-roll__name">{weapon.name}</span>
            <span className="num">{weapon.kills}</span>
            <span className="num weapon-roll__share">{percent(weapon.share)}</span>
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

export const EmptyState = memo(function EmptyState({
  title,
  detail,
}: EmptyStateProps) {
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

/** Small date + mode stamp shared by history rows. */
export const MatchStamp = memo(function MatchStamp({ match }: { match: MatchRow }) {
  return (
    <span className="stamp">
      {matchDate(match.startedAt)} · {match.mode || match.queue}
    </span>
  );
});
