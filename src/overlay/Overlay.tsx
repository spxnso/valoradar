import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { RankBadge } from "../components/RankBadge";
import { deltaLabel, percent, phaseLabel, ratio } from "../lib/format";
import { saveOverlayPosition } from "../lib/api";
import { OVERLAY_VISIBILITY_EVENT } from "../lib/api";
import { useSnapshot } from "../lib/store";
import type { PlayerView, Snapshot } from "../lib/types";

/** A Valorant lobby is always five per side; the panel reserves the slots so
 *  arriving data fills cells in place instead of resizing the panel. */
const SLOTS_PER_TEAM = 5;

/** Muted dash: the only thing a missing value ever renders as. */
const Dash = memo(function Dash() {
  return <span className="vr-dash">–</span>;
});

interface RowProps {
  /** `null` renders an empty slot (player not known yet). */
  player: PlayerView | null;
}

/**
 * One scoreboard row: agent portrait, Riot ID, rank badge + RR, level, K/D and
 * win rate (last five games), one fact per cell, tabular figures.
 *
 * Memoised on the player reference: the store reconciles roster entries by
 * reference, so a row only re-renders when this player's own data changed.
 */
const PlayerRow = memo(function PlayerRow({ player }: RowProps) {
  // Values are derived as nullable strings up front: a missing value is only
  // ever rendered as the muted dash.
  const known = Boolean(player?.known && player.rankTier);
  const hasStats = Boolean(player && player.matches > 0);
  const isSelf = Boolean(player?.isSelf);
  // Riot hides the Riot ID of an incognito player but never the agent they
  // locked, so the agent name stands in for the name cell.
  const name = player?.name?.trim() || (player?.incognito ? player.agent : "");
  const nameClass = player?.name?.trim() ? "vr-name" : "vr-name vr-name--agent";
  const rr = known && player ? String(player.rr) : null;
  const level = player?.level ? String(player.level) : null;
  const kd = hasStats && player ? ratio(player.kd) : null;
  const winRate = hasStats && player ? percent(player.winRate) : null;
  // The last-game RR change is only meaningful for the local player; showing it
  // for all ten rows would add a second number per cell and break the density.
  const delta =
    isSelf && player && player.rrDelta !== 0 ? deltaLabel(player.rrDelta) : "";
  const className = [
    "vr-row",
    isSelf ? "vr-row--self" : "",
    player ? "" : "vr-row--empty",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <li className={className}>
      {player?.agentIcon ? (
        <img
          className="vr-agent"
          src={player.agentIcon}
          alt=""
          width={20}
          height={20}
          loading="lazy"
          decoding="async"
          draggable={false}
          onError={(event) => {
            event.currentTarget.style.visibility = "hidden";
          }}
        />
      ) : (
        <Dash />
      )}
      <span
        className={nameClass}
        title={
          player
            ? player.name
              ? `${player.name}#${player.tag}`
              : `${player.agent || "unknown agent"} · incognito`
            : ""
        }
      >
        {name || <Dash />}
        {delta ? (
          <em
            className={
              delta.startsWith("-") ? "vr-delta delta-down" : "vr-delta delta-up"
            }
          >
            {delta}
          </em>
        ) : null}
      </span>
      {known && player ? (
        <RankBadge
          tier={player.rankTier}
          icon={player.rankIcon}
          color={player.rankColor}
          name={player.rankName}
          size={18}
        />
      ) : (
        <Dash />
      )}
      <span className="vr-num">{rr ?? <Dash />}</span>
      <span className="vr-num">{level ?? <Dash />}</span>
      <span className="vr-num">{kd ?? <Dash />}</span>
      <span className="vr-num">{winRate ?? <Dash />}</span>
    </li>
  );
});

interface TeamProps {
  title: string;
  enemy?: boolean;
  players: PlayerView[];
}

const Team = memo(function Team({ title, enemy, players }: TeamProps) {
  const slots = useMemo(() => {
    const filled: (PlayerView | null)[] = players.slice(0, SLOTS_PER_TEAM);
    while (filled.length < SLOTS_PER_TEAM) filled.push(null);
    return filled;
  }, [players]);

  return (
    <section className="vr-team">
      <h2 className={`vr-team__title${enemy ? " vr-team__title--enemy" : ""}`}>
        {title}
      </h2>
      <ul className="vr-rows">
        {slots.map((player, index) => (
          <PlayerRow key={player?.puuid ?? `slot-${index}`} player={player} />
        ))}
      </ul>
    </section>
  );
});

/** Column labels, aligned to the same grid as the rows. */
const ColumnLabels = memo(function ColumnLabels() {
  return (
    <div className="vr-cols" aria-hidden="true">
      <span />
      <span>Player</span>
      <span />
      <span className="vr-num">RR</span>
      <span className="vr-num">Lvl</span>
      <span className="vr-num">K/D</span>
      <span className="vr-num">WR</span>
    </div>
  );
});

/** Title bar: phase on the left, fetch state on the right, drag anywhere. */
const TitleBar = memo(function TitleBar({ snapshot }: { snapshot: Snapshot }) {
  const status = snapshot.fetching ? `loading ${snapshot.fetching}` : "";
  const onPointerDown = useCallback((event: React.PointerEvent<HTMLElement>) => {
    if (event.button !== 0) return;
    // Only reaches us when click-through is off, i.e. when the user is
    // deliberately repositioning the overlay.
    void getCurrentWindow().startDragging();
  }, []);
  return (
    <header className="vr-title" onPointerDown={onPointerDown}>
      <span className="vr-title__mark" />
      <span className="vr-title__phase">{phaseLabel(snapshot.phase)}</span>
      <span className="vr-title__status">{status}</span>
    </header>
  );
});

/** Persists the dragged position, in 8px steps, without owning a timer. */
function usePersistPosition() {
  const last = useRef<{ x: number; y: number } | null>(null);
  useEffect(() => {
    const pending = getCurrentWindow().onMoved(({ payload }) => {
      const previous = last.current;
      last.current = payload;
      if (previous) {
        const moved =
          Math.abs(payload.x - previous.x) + Math.abs(payload.y - previous.y);
        if (moved < 8) return;
      }
      void saveOverlayPosition().catch(() => {
        /* losing a drag position is never worth breaking the overlay over */
      });
    });
    return () => {
      void pending.then((stop) => stop());
    };
  }, []);
}

/**
 * Overlay window (`index.html#/overlay`).
 *
 * A single panel docked to the top-right corner of the game, under the kill
 * feed. Geometry and palette come from `design-tokens.css`; the window is
 * created by Rust when agent select starts and destroyed when the match ends,
 * so nothing here renders outside a game.
 */
export function Overlay() {
  const snapshot = useSnapshot();
  // The panel is only on screen while the scoreboard key is held. The window
  // itself is hidden by Rust; this flag drives the 150 ms fade.
  const [visible, setVisible] = useState(false);

  usePersistPosition();

  useEffect(() => {
    const pending = listen<boolean>(OVERLAY_VISIBILITY_EVENT, (event) =>
      setVisible(event.payload),
    );
    return () => {
      void pending.then((stop) => stop());
    };
  }, []);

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
    <div className={`vr-root${visible ? " is-visible" : ""}`}>
      <div className="vr-panel">
        <div className="vr-panel__fill">
          <TitleBar snapshot={snapshot} />
          <ColumnLabels />
          <Team title="Allies" players={allies} />
          <div className="vr-separator" />
          <Team title="Enemies" enemy players={enemies} />
        </div>
      </div>
    </div>
  );
}
