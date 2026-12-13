import { memo, useCallback, useEffect, useRef, useState } from "react";
import { RankBadge } from "../components/RankBadge";
import { searchPlayers } from "../lib/api";
import { relativeTime, riotId } from "../lib/format";
import { DASH } from "../lib/format";
import { useGameData, tierOf } from "../lib/gamedata";
import type { DirectoryEntry } from "../lib/types";

interface SearchProps {
  onSelect: (entry: DirectoryEntry) => void;
}

/**
 * Riot ID search over the players Valoradar has already seen.
 *
 * Riot has no public name -> PUUID lookup, so the directory is the local cache
 * of everyone met in a lobby. Queries are debounced by 250 ms and cancelled by
 * sequence number, so typing never races an older answer onto the screen.
 */
export const PlayerSearch = memo(function PlayerSearch({ onSelect }: SearchProps) {
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<DirectoryEntry[]>([]);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const sequence = useRef(0);
  const game = useGameData();

  const run = useCallback((text: string) => {
    const ticket = ++sequence.current;
    setBusy(true);
    searchPlayers(text)
      .then((next) => {
        if (ticket !== sequence.current) return;
        setResults(next);
      })
      .catch(() => {
        if (ticket === sequence.current) setResults([]);
      })
      .finally(() => {
        if (ticket === sequence.current) setBusy(false);
      });
  }, []);

  useEffect(() => {
    const handle = setTimeout(() => run(query), 250);
    return () => clearTimeout(handle);
  }, [query, run]);

  const close = useCallback(() => setOpen(false), []);

  return (
    <div className="search">
      <input
        className="search__input"
        type="search"
        placeholder="Search Riot ID"
        value={query}
        spellCheck={false}
        onChange={(event) => {
          setQuery(event.target.value);
          setOpen(true);
        }}
        onFocus={() => setOpen(true)}
        onBlur={() => setTimeout(close, 120)}
        aria-label="Search players by Riot ID"
      />
      {open ? (
        <ul className="search__results">
          {busy && results.length === 0 ? (
            <li className="search__empty">Searching…</li>
          ) : results.length === 0 ? (
            <li className="search__empty">
              {query
                ? "Nobody seen with that Riot ID yet"
                : "Players you meet in a lobby land here"}
            </li>
          ) : (
            results.map((entry) => {
              const tier = tierOf(game, entry.rankTier);
              return (
                <li key={entry.puuid}>
                  <button
                    className="search__row"
                    onMouseDown={(event) => event.preventDefault()}
                    onClick={() => {
                      setOpen(false);
                      onSelect(entry);
                    }}
                  >
                    <RankBadge
                      tier={entry.rankTier}
                      icon={tier?.icon ?? ""}
                      color={tier?.color ?? "#5A6672"}
                      name={tier?.name ?? ""}
                      size={18}
                    />
                    <span className="search__name">
                      {riotId(entry.name, entry.tag)}
                      {entry.isSelf ? <span className="party party--self">YOU</span> : null}
                    </span>
                    <span className="search__meta">
                      {entry.seenAt ? relativeTime(entry.seenAt) : DASH}
                    </span>
                  </button>
                </li>
              );
            })
          )}
        </ul>
      ) : null}
    </div>
  );
});
