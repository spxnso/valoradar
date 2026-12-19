import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { RankBadge } from "../components/RankBadge";
import {
  count,
  DASH,
  deltaLabel,
  percent,
  phaseLabel,
  ratio,
} from "../lib/format";
import {
  getOverlayVisible,
  saveOverlayPosition,
  OVERLAY_VISIBILITY_EVENT,
} from "../lib/api";
import { useSnapshot } from "../lib/store";
import type { PlayerView, Snapshot, StatColumn } from "../lib/types";

/** A Valorant lobby is always five per side; the panel reserves the slots so
 *  arriving data fills cells in place instead of resizing the panel. */
const SLOTS_PER_TEAM = 5;
/** Free-for-all modes (deathmatch, arena) can seat up to twelve players. */
const MAX_FREE_FOR_ALL = 12;

/** Muted dash: the only thing a missing value ever renders as. */
const Dash = memo(function Dash() {
  return <span className="vr-dash">{DASH}</span>;
});

interface ColumnSpec {
  /** Header label, uppercase and condensed in the stylesheet. */
  label: string;
  /** Fixed width in px so a value swapping in never shifts the row. */
  width: number;
  /** Tooltip spelling out what the number covers. */
  title: string;
}

/**
 * The single source of truth for the stat cells.
 *
 * A mode picks its columns from the Rust registry (`snapshot.gameMode.columns`)
 * and this table turns them into fixed-width cells, so competitive keeps
 * RR · K/D · HS · PEAK while deathmatch shows kills · K/D · HS · PEAK in the
 * same layout. Win rate left the overlay rows when the peak badge took its
 * slot (the 320 px panel cannot fund a fifth stat column); it stays on the
 * dashboard, and the spec is kept so the type stays total.
 */
const COLUMN_SPECS: Record<StatColumn, ColumnSpec> = {
  rr: { label: "RR", width: 34, title: "Ranked rating" },
  level: { label: "LVL", width: 28, title: "Account level" },
  kd: { label: "K/D", width: 34, title: "Kills per death, last matches" },
  winRate: { label: "WR", width: 36, title: "Win rate, last matches" },
  hs: { label: "HS", width: 32, title: "Headshot percentage, last matches" },
  kills: { label: "K", width: 30, title: "Kills in the loaded matches" },
  peak: { label: "PEAK", width: 32, title: "Peak rank reached" },
  placement: { label: "#", width: 24, title: "Placement" },
};

/** Value for one cell, or `null` when the mode/the payload has no answer. */
function cellValue(player: PlayerView | null, column: StatColumn): string | null {
  if (!player) return null;
  switch (column) {
    case "rr":
      // The column only exists in ranked queues; `null` here means Riot did
      // not report a rating, which is a dash and never a zero.
      return player.rr === null ? null : String(player.rr);
    case "level":
      return player.level === null ? null : String(player.level);
    case "kd":
      return player.matches > 0 ? ratio(player.kd) : null;
    case "winRate":
      return player.matches > 0 ? percent(player.winRate) : null;
    case "hs":
      return player.matches > 0 ? percent(player.hsPct) : null;
    case "kills":
      return player.matches > 0 ? count(player.kills) : null;
    case "peak":
      // A badge cell, not a numeral: rendered by PlayerRow, never here.
      return null;
    default:
      // `placement` is registered for future payloads but no endpoint reports
      // it yet: render the dash instead of inventing a zero.
      return null;
  }
}

interface RowProps {
  /** `null` renders an empty slot (player not known yet). */
  player: PlayerView | null;
  columns: StatColumn[];
  /** True in ranked queues: the only place a missing tier renders a dash. */
  showRank: boolean;
}

/**
 * One scoreboard row: agent portrait, Riot ID with the rank badge attached,
 * then one fact per cell — the density and order of the in-game scoreboard.
 *
 * Memoised on the player reference: the store reconciles roster entries by
 * reference, so a row only re-renders when this player's own data changed.
 */
const PlayerRow = memo(function PlayerRow({ player, columns, showRank }: RowProps) {
  const known = Boolean(player?.known && player.rankTier);
  const isSelf = Boolean(player?.isSelf);
  // Riot hides the Riot ID of an incognito player but never the agent they
  // locked, so the agent name stands in for the name cell.
  const name = player?.name?.trim() || (player?.incognito ? player.agent : "");
  const nameClass = player?.name?.trim() ? "vr-name" : "vr-name vr-name--agent";
  // The RR swing only means something in a ranked queue; in deathmatch or
  // arena the row would carry a number the mode does not have.
  const delta = isSelf && showRank ? deltaLabel(player?.rrDelta ?? null) : "";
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
        <span className="vr-name__text">{name || <Dash />}</span>
        {/* The badge rides beside the Riot ID, the way the client pairs the
            rank icon with a name. It is inlined rather than given its own
            column so it can never be read as belonging to the RR cell.
            A tier is a property of the player, not of the queue: deathmatch
            and the arena lobbies report no RR column but their players are
            still ranked, so the badge shows there too. Only a *ranked* queue
            spends a dash on a tier Riot has not reported yet. */}
        {player ? (
          known ? (
            <RankBadge
              tier={player.rankTier}
              icon={player.rankIcon}
              color={player.rankColor}
              name={player.rankName}
              size={18}
            />
          ) : showRank ? (
            <span className="vr-badge-dash">
              <Dash />
            </span>
          ) : null
        ) : null}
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
      {columns.map((column) => {
        if (column === "peak") {
          // The peak rank is a badge, not a number: the same RankBadge as the
          // name cell, but in its own labelled column so the two can never be
          // read as one. A player with no reported peak gets the muted dash.
          return (
            <span
              key={column}
              className="vr-num vr-peak"
              title={COLUMN_SPECS[column].title}
            >
              {player ? (
                <RankBadge
                  tier={player.peakTier}
                  icon={player.peakIcon}
                  color={player.peakColor}
                  name={
                    player.peakName ? `Peak: ${player.peakName}` : "Peak rank"
                  }
                  size={16}
                />
              ) : (
                <Dash />
              )}
            </span>
          );
        }
        const value = cellValue(player, column);
        return (
          <span
            key={column}
            className="vr-num"
            title={COLUMN_SPECS[column].title}
          >
            {value ?? <Dash />}
          </span>
        );
      })}
    </li>
  );
});

interface TeamProps {
  title: string;
  enemy?: boolean;
  players: PlayerView[];
  columns: StatColumn[];
  showRank: boolean;
  slots: number;
}

const Team = memo(function Team({
  title,
  enemy,
  players,
  columns,
  showRank,
  slots,
}: TeamProps) {
  const filled = useMemo(() => {
    const rows: (PlayerView | null)[] = players.slice(0, slots);
    while (rows.length < slots) rows.push(null);
    return rows;
  }, [players, slots]);

  return (
    <section className="vr-team">
      <h2 className={`vr-team__title${enemy ? " vr-team__title--enemy" : ""}`}>
        {title}
      </h2>
      <ul className="vr-rows">
        {filled.map((player, index) => (
          <PlayerRow
            key={player?.puuid ?? `slot-${index}`}
            player={player}
            columns={columns}
            showRank={showRank}
          />
        ))}
      </ul>
    </section>
  );
});

/** Column labels, aligned to the same grid as the rows. */
const ColumnLabels = memo(function ColumnLabels({
  columns,
}: {
  columns: StatColumn[];
}) {
  return (
    <div className="vr-cols" aria-hidden="true">
      {/* The game's scoreboard has no header over the name column, and at 320 px
          a "PLAYER" label only crowds the agent portraits. */}
      <span />
      <span />
      {columns.map((column) => (
        <span key={column} className="vr-num">
          {COLUMN_SPECS[column].label}
        </span>
      ))}
    </div>
  );
});

/** Title bar: mode and phase on the left, fetch state on the right. */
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
      <span className="vr-title__mode">{snapshot.gameMode.name}</span>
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
 * created by Rust when agent select starts and hidden when the match ends, so
 * nothing here renders outside a game.
 *
 * The column set is the one the active mode declares: competitive keeps
 * RR · K/D · HS · PEAK, casual queues swap RR for the account level, and the
 * score modes (deathmatch, arena) show kills · K/D · HS · PEAK. The rank badge
 * rides next to the Riot ID in every mode; the peak badge has its own column.
 */
export function Overlay() {
  const snapshot = useSnapshot();
  // The panel is only on screen while the scoreboard key is held. The window
  // itself is hidden by Rust; this flag drives the 150 ms fade.
  const [visible, setVisible] = useState(false);

  usePersistPosition();

  useEffect(() => {
    // Subscribe first, then pull: the window can be shown before this webview
    // finishes loading, and the show event is emitted once. Without the pull the
    // panel would stay at opacity 0 — a transparent window over the game, which
    // is exactly the bug this replaced.
    const pending = listen<boolean>(OVERLAY_VISIBILITY_EVENT, (event) =>
      setVisible(event.payload),
    );
    void getOverlayVisible()
      .then(setVisible)
      .catch(() => undefined);
    return () => {
      void pending.then((stop) => stop());
    };
  }, []);

  const mode = snapshot.gameMode;
  const columns = mode.columns;
  const showRank = mode.ranked;
  const teamBased = mode.teamBased;

  // Both grid templates are derived from the column set, so the header and the
  // rows can never drift apart, and a value swap never changes a width.
  const grid = useMemo(() => {
    const stats = columns
      .map((column) => ` ${COLUMN_SPECS[column].width}px`)
      .join("");
    return `20px minmax(0, 1fr)${stats}`;
  }, [columns]);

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
      <div
        className={teamBased ? "vr-panel" : "vr-panel vr-panel--ffa"}
        style={{ "--vr-grid": grid } as CSSProperties}
      >
        <div className="vr-panel__fill">
          <TitleBar snapshot={snapshot} />
          <ColumnLabels columns={columns} />
          {teamBased ? (
            <>
              <Team
                title="Allies"
                players={allies}
                columns={columns}
                showRank={showRank}
                slots={SLOTS_PER_TEAM}
              />
              <div className="vr-separator" />
              <Team
                title="Enemies"
                enemy
                players={enemies}
                columns={columns}
                showRank={showRank}
                slots={SLOTS_PER_TEAM}
              />
            </>
          ) : (
            <Team
              title="Lobby"
              players={snapshot.roster}
              columns={columns}
              showRank={showRank}
              // Free-for-all: one list, padded only to the players actually in
              // the lobby (deathmatch seats up to twelve, arena eight).
              slots={Math.min(MAX_FREE_FOR_ALL, snapshot.roster.length)}
            />
          )}
        </div>
      </div>
    </div>
  );
}
