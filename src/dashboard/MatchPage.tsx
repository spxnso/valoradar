/**
 * Match page: one finished game, both teams, every player.
 *
 * Every number comes from the stored match record the Rust side built once, so
 * opening a match twice costs nothing and the columns never shift.
 */
import { useEffect, useState } from "react";
import { AgentIcon } from "../components/AgentIcon";
import { RankBadge } from "../components/RankBadge";
import { getMatch } from "../lib/api";
import { count, matchDate, percent, ratio } from "../lib/format";
import { useGameData, mapArt, mapLabel } from "../lib/gamedata";
import type { MatchPlayer, MatchTeam, MatchView } from "../lib/types";
import { DASH as DASH_CHAR } from "../lib/format";
import { EmptyState, StatusBanner } from "./panels";

interface MatchPageProps {
  matchId: string;
  fallbackMap?: string;
  onBack: () => void;
  onOpenPlayer: (puuid: string) => void;
}

/** One player line of the scoreboard. */
const PlayerLine = ({
  player,
  onOpen,
}: {
  player: MatchPlayer;
  onOpen: (puuid: string) => void;
}) => {
  const name = player.name ? `${player.name}${player.tag ? `#${player.tag}` : ""}` : "";
  return (
    <li
      className={player.isSelf ? "mline mline--self" : "mline"}
      role="button"
      tabIndex={0}
      onClick={() => {
        if (player.puuid) onOpen(player.puuid);
      }}
      onKeyDown={(event) => {
        if ((event.key === "Enter" || event.key === " ") && player.puuid) {
          event.preventDefault();
          onOpen(player.puuid);
        }
      }}
    >
      <AgentIcon icon={player.agentIcon} name={player.agent || "?"} size={24} />
      <span className="mline__identity">
        <span className="mline__name">
          {name || (player.incognito ? DASH_CHAR : "Hidden player")}
          {player.isSelf ? <span className="party party--self">YOU</span> : null}
        </span>
        <span className="mline__agent">{player.agent || DASH_CHAR}</span>
      </span>
      <span className="mline__rank">
        <RankBadge
          tier={player.rankTier}
          icon={player.rankIcon}
          color={player.rankColor}
          name={player.rankName}
          size={18}
        />
      </span>
      <span className="num">{count(player.level)}</span>
      <span className="num">
        {player.kills}/{player.deaths}/{player.assists}
      </span>
      <span className="num">{ratio(player.kd)}</span>
      <span className="num">{percent(player.hsPct)}</span>
      <span className="num">{player.acs === null ? DASH_CHAR : player.acs}</span>
      <span className="num">{player.damage === null ? DASH_CHAR : player.damage}</span>
    </li>
  );
};

/** One team column. */
const TeamBlock = ({
  team,
  onOpen,
}: {
  team: MatchTeam;
  onOpen: (puuid: string) => void;
}) => (
  <section className={team.ally ? "mteam mteam--ally" : "mteam"}>
    <header className="mteam__head">
      <h2 className="mteam__title">{team.title}</h2>
      <span className={team.won ? "mteam__score mteam__score--won" : "mteam__score"}>
        {team.rounds}
        {team.won ? <span className="mteam__won">WIN</span> : null}
      </span>
    </header>
    <div className="mline mline--head" aria-hidden="true">
      <span />
      <span>Player</span>
      <span>Rank</span>
      <span className="num">Lvl</span>
      <span className="num">K/D/A</span>
      <span className="num">K/D</span>
      <span className="num">HS%</span>
      <span className="num">ACS</span>
      <span className="num">Dmg</span>
    </div>
    <ul className="mteam__list">
      {team.players.map((player) => (
        <PlayerLine key={player.puuid || player.name} player={player} onOpen={onOpen} />
      ))}
    </ul>
    <TeamTotals team={team} />
  </section>
);

/** Footer row: the numbers a coach would add up by hand. */
const TeamTotals = ({ team }: { team: MatchTeam }) => {
  if (team.players.length === 0) return null;
  const damage = team.players.reduce((sum, player) => sum + (player.damage ?? 0), 0);
  const knownAcs = team.players.filter((player) => player.acs !== null);
  const acs =
    knownAcs.length === 0
      ? null
      : Math.round(
          knownAcs.reduce((sum, player) => sum + (player.acs ?? 0), 0) / knownAcs.length,
        );
  return (
    <div className="mline mline--total" aria-hidden="true">
      <span />
      <span className="mline__identity">TEAM TOTAL</span>
      <span />
      <span />
      <span className="num">
        {team.players.reduce((sum, player) => sum + player.kills, 0)} K
      </span>
      <span />
      <span />
      <span className="num">{acs === null ? DASH_CHAR : acs}</span>
      <span className="num">
        {damage === 0 ? DASH_CHAR : damage.toLocaleString("en-US")}
      </span>
    </div>
  );
};

/** The page itself. */
export function MatchPage({ matchId, fallbackMap, onBack, onOpenPlayer }: MatchPageProps) {
  const [match, setMatch] = useState<MatchView | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const data = useGameData();

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError("");
    getMatch(matchId)
      .then((next) => {
        if (!cancelled) setMatch(next);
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
  }, [matchId]);

  const splash = match ? mapArt(data, match.mapId, match.splash) : "";
  const map = match ? mapLabel(data, match.mapId, match.map) : fallbackMap ?? "";

  return (
    <div className="match-page">
      <button className="link match-page__back" onClick={onBack}>
        ← Back
      </button>

      {error ? (
        <StatusBanner
          tone="warn"
          title="Could not load this match"
          detail={`${error} — Riot keeps match details for a limited time.`}
        />
      ) : null}

      {loading && !match ? (
        <div className="card player-skeleton">
          <span className="skeleton skeleton--title" />
          <span className="skeleton skeleton--block" />
        </div>
      ) : null}

      {match ? (
        <>
          <section className="card match-hero">
            {splash ? (
              <img
                className="match-hero__art"
                src={splash}
                alt=""
                loading="lazy"
                decoding="async"
                onError={(event) => {
                  event.currentTarget.style.display = "none";
                }}
              />
            ) : null}
            <div className="match-hero__body">
              <p className="eyebrow">
                {match.mode || match.queue}
                {match.ranked ? " · RANKED" : ""}
              </p>
              <h1 className="match-hero__map">{map || DASH_CHAR}</h1>
              <p className="match-hero__meta">
                <span>{matchDate(match.startedAt)}</span>
                <span className="dot-sep" />
                <span>{match.queue || "queue"}</span>
                <span className="dot-sep" />
                <span>{match.teams.reduce((sum, team) => sum + team.players.length, 0)} PLAYERS</span>
              </p>
            </div>
            <div className="match-hero__score">
              <span
                className={
                  match.outcome === "win"
                    ? "match-hero__outcome match-hero__outcome--win"
                    : match.outcome === "loss"
                      ? "match-hero__outcome"
                      : "match-hero__outcome match-hero__outcome--none"
                }
              >
                {match.outcome === "win" ? "VICTORY" : match.outcome === "loss" ? "DEFEAT" : "NO RESULT"}
              </span>
              <span className="match-hero__value">{match.score || DASH_CHAR}</span>
            </div>
          </section>

          {match.teams.length === 0 ? (
            <EmptyState
              title="No scoreboard"
              detail="Riot returned no players for this match."
            />
          ) : (
            <div className="match-teams">
              {match.teams.map((team) => (
                <TeamBlock key={team.teamId} team={team} onOpen={onOpenPlayer} />
              ))}
            </div>
          )}
        </>
      ) : null}
    </div>
  );
}
