import { memo, useMemo } from "react";
import { AgentIcon } from "../components/AgentIcon";
import { RankBadge } from "../components/RankBadge";
import { deltaLabel, percent, phaseLabel, ratio, riotId } from "../lib/format";
import type { PlayerView, Snapshot } from "../lib/types";
import { useSnapshot } from "../lib/store";

interface RowProps {
  player: PlayerView;
}

/**
 * One lobby row. Memoised: the store reconciles roster entries by reference, so
 * this only re-renders when this player's own data changed.
 */
const PlayerRow = memo(function PlayerRow({ player }: RowProps) {
  const known = player.known;
  // K/D and win rate exist only when the five-game aggregate was loaded.
  const hasStats = player.matches > 0;
  return (
    <li className={`row ${player.ally ? "row-ally" : "row-enemy"}`}>
      <AgentIcon icon={player.agentIcon} name={player.agent || "?"} />
      <div className="row-main">
        <div className="row-top">
          <span className="row-name" title={riotId(player.name, player.tag)}>
            {riotId(player.name, player.tag)}
          </span>
          {player.isSelf ? <span className="tag-you">you</span> : null}
        </div>
        <div className="row-rank">
          <RankBadge
            tier={player.rankTier}
            icon={player.rankIcon}
            color={player.rankColor}
            name={player.rankName || "Unknown"}
          />
          <span className="row-rank-name" style={{ color: player.rankColor }}>
            {known ? player.rankName || "Unranked" : "Unknown"}
          </span>
          {known && player.rankTier > 0 ? (
            <span className="row-rr">
              {player.rr} RR
              {player.rrDelta ? (
                <em className={player.rrDelta > 0 ? "delta-up" : "delta-down"}>
                  {deltaLabel(player.rrDelta)}
                </em>
              ) : null}
            </span>
          ) : null}
        </div>
      </div>
      <div className="row-stats">
        <span className="row-level">Lv {player.level || "?"}</span>
        <span className="row-kd">
          K/D <strong>{hasStats ? ratio(player.kd) : "–"}</strong>
        </span>
        <span className="row-wr">{hasStats ? percent(player.winRate) : "–"} WR</span>
      </div>
    </li>
  );
});

interface ColumnProps {
  title: string;
  players: PlayerView[];
  emptyHint: string;
}

const Column = memo(function Column({ title, players, emptyHint }: ColumnProps) {
  return (
    <section className="column">
      <h2 className="column-title">{title}</h2>
      <ul className="column-list">
        {players.length === 0 ? <li className="row row-empty">{emptyHint}</li> : null}
        {players.map((player) => (
          <PlayerRow key={player.puuid} player={player} />
        ))}
      </ul>
    </section>
  );
});

/** Compact status line shared by both columns. */
const StatusLine = memo(function StatusLine({ snapshot }: { snapshot: Snapshot }) {
  const status = snapshot.fetching
    ? `loading stats · ${snapshot.fetching} left`
    : snapshot.mode === "mock"
      ? "mock data"
      : "all players cached";
  return (
    <header className="overlay-head">
      <span className="overlay-brand">VALORADAR</span>
      <span className={`phase-chip phase-${snapshot.phase}`}>
        {phaseLabel(snapshot.phase)}
      </span>
      <span className="overlay-status">{status}</span>
    </header>
  );
});

/**
 * Overlay window (`index.html#/overlay`).
 *
 * Renders nothing outside agent select and live matches; the window itself is
 * hidden by Rust in those phases, so this component is not even mounted then.
 */
export function Overlay() {
  const snapshot = useSnapshot();
  const allies = useMemo(
    () => snapshot.roster.filter((player) => player.ally),
    [snapshot.roster],
  );
  const enemies = useMemo(
    () => snapshot.roster.filter((player) => !player.ally),
    [snapshot.roster],
  );

  if (snapshot.phase !== "agent_select" && snapshot.phase !== "in_match") {
    return null;
  }

  return (
    <div className="overlay-root">
      <StatusLine snapshot={snapshot} />
      <div className="overlay-columns">
        <Column title="Allies" players={allies} emptyHint="loading allies…" />
        <Column title="Enemies" players={enemies} emptyHint="loading enemies…" />
      </div>
    </div>
  );
}
