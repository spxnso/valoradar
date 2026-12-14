/**
 * Riot ID search.
 *
 * Two sources, one box:
 *  * `name#tag` typed in full -> the keyed community API, scoped to a region.
 *  * anything else -> instant local results (players this app has seen).
 *
 * Without a key the box still works, but only over the local directory and it
 * says so, with the one line that explains how to change that.
 */
import { memo, useCallback, useEffect, useRef, useState } from "react";
import { RankBadge } from "../components/RankBadge";
import { searchPlayers } from "../lib/api";
import { DASH, relativeTime, riotId } from "../lib/format";
import { tierOf, useGameData } from "../lib/gamedata";
import type { DirectoryEntry } from "../lib/types";

/** What a search result opens. */
export type SearchTarget =
  | { kind: "puuid"; puuid: string }
  | { kind: "riot-id"; region: string; name: string; tag: string };

interface SearchProps {
  onSelect: (target: SearchTarget) => void;
  /** Region used for name#tag lookups. */
  region: string;
  onRegionChange: (region: string) => void;
  regions: { id: string; label: string }[];
  /** True when a community-API key is stored. */
  configured: boolean;
  /** Opens Settings when a lookup needs a key. */
  onOpenSettings?: () => void;
}

/** Splits `name#tag` into its two parts, or `null` when there is no tag. */
export function parseRiotId(raw: string): { name: string; tag: string } | null {
  const trimmed = raw.trim().replace(/^#/, "");
  const hash = trimmed.lastIndexOf("#");
  if (hash <= 0 || hash === trimmed.length - 1) return null;
  const name = trimmed.slice(0, hash).trim();
  const tag = trimmed.slice(hash + 1).trim();
  if (!name || !tag) return null;
  return { name, tag };
}

export const PlayerSearch = memo(function PlayerSearch({
  onSelect,
  region,
  onRegionChange,
  regions,
  configured,
  onOpenSettings,
}: SearchProps) {
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<DirectoryEntry[]>([]);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const sequence = useRef(0);
  const root = useRef<HTMLDivElement>(null);
  const game = useGameData();

  // Only the local directory needs a round trip; a full Riot ID is opened on
  // submit so one lookup never turns into one request per keystroke.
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

  // Any press outside the box dismisses the panel: the header stays mounted
  // while views change, so focus alone is not enough to tell it to go away.
  useEffect(() => {
    if (!open) return;
    const away = (event: PointerEvent) => {
      const node = root.current;
      if (node && !node.contains(event.target as Node)) setOpen(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    document.addEventListener("pointerdown", away, true);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", away, true);
      document.removeEventListener("keydown", escape);
    };
  }, [open]);
  const riotIdTarget = parseRiotId(query);

  const submit = useCallback(() => {
    if (!riotIdTarget) return;
    setOpen(false);
    onSelect({ kind: "riot-id", region, ...riotIdTarget });
  }, [riotIdTarget, onSelect, region]);

  return (
    <div className="search" ref={root}>
      <input
        className="search__input"
        type="search"
        placeholder="Search Riot ID · name#tag"
        value={query}
        spellCheck={false}
        onChange={(event) => {
          setQuery(event.target.value);
          setOpen(true);
        }}
        onFocus={() => setOpen(true)}
        onBlur={() => setTimeout(close, 120)}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            submit();
          }
        }}
        aria-label="Search players by Riot ID"
      />
      {open ? (
        <div className="search__panel">
          {riotIdTarget ? (
            <button
              className="search__submit"
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => {
                if (configured) {
                  submit();
                  return;
                }
                // The row doubles as the "add a key" affordance: close the
                // popover and land on the setting that fixes it.
                setOpen(false);
                onOpenSettings?.();
              }}
            >
              <span className="search__submit-label">
                {riotIdName(riotIdTarget.name, riotIdTarget.tag)}
              </span>
              <span className="search__submit-hint">
                {configured
                  ? `Look up in ${region.toUpperCase()}`
                  : "Global search needs an API key — open settings"}
              </span>
            </button>
          ) : null}
          <ul className="search__results">
            {busy && results.length === 0 ? (
              <li className="search__empty">Searching…</li>
            ) : results.length === 0 && riotIdTarget ? null : results.length === 0 ? (
              <li className="search__empty">
                {riotIdTarget
                  ? "Not in your local cache — press Enter to look it up."
                  : query
                    ? "Nobody seen with that name yet — type name#tag to search anywhere."
                    : configured
                      ? "Type name#tag to search any player, or start typing to filter players you met."
                      : "Filtering the players you met. Add a key in Settings → Global search to look up anyone."}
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
                        onSelect({ kind: "puuid", puuid: entry.puuid });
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
          {regions.length > 0 ? (
            <label className="search__region">
              <span>Region</span>
              <select
                value={region}
                onChange={(event) => onRegionChange(event.target.value)}
                onMouseDown={(event) => event.stopPropagation()}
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
      ) : null}
    </div>
  );
});

function riotIdName(name: string, tag: string): string {
  return `${name}#${tag}`;
}
