/** Small formatting helpers (kept dependency-free on purpose). */

/** The only thing a missing value ever renders as: a muted dash. */
export const DASH = "–";

export function riotId(name: string, tag: string): string {
  if (!name) return "Unknown";
  return tag ? `${name}#${tag}` : name;
}

/** `null` means "Riot did not report it" — never format that as `0`. */
export function percent(value: number | null | undefined): string {
  if (value === null || value === undefined || Number.isNaN(value)) return DASH;
  return `${value.toFixed(0)}%`;
}

export function ratio(value: number | null | undefined): string {
  if (value === null || value === undefined || Number.isNaN(value)) return DASH;
  return value.toFixed(1);
}

/** Integer cell (`RR`, level, kills); `null` and `0` are different answers. */
export function count(value: number | null | undefined): string {
  if (value === null || value === undefined || Number.isNaN(value)) return DASH;
  return String(value);
}

export function rankLabel(
  rankName: string,
  rr: number | null,
  known: boolean,
): string {
  if (!known && !rankName) return "Unknown";
  if (!rankName || rankName === "Unranked") return "Unranked";
  return rr === null ? rankName : `${rankName} · ${rr} RR`;
}

export function relativeTime(unixSeconds: number): string {
  if (!unixSeconds) return "";
  const seconds = Math.max(0, Math.floor(Date.now() / 1000) - unixSeconds);
  if (seconds < 60) return "just now";
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.floor(hours / 24);
  if (days < 30) return `${days}d ago`;
  return new Date(unixSeconds * 1000).toLocaleDateString();
}

/** `+15` / `-8`; empty string when the change is unknown or zero. */
export function deltaLabel(delta: number | null | undefined): string {
  if (!delta) return "";
  return delta > 0 ? `+${delta}` : `${delta}`;
}

export function phaseLabel(phase: string): string {
  switch (phase) {
    case "agent_select":
      return "Agent select";
    case "in_match":
      return "In match";
    case "menu":
      return "Menu";
    default:
      return "Offline";
  }
}

/** `win` / `loss` / `none` -> the label the scoreboard shows. */
export function outcomeLabel(outcome: string): string {
  switch (outcome) {
    case "win":
      return "WIN";
    case "loss":
      return "LOSS";
    default:
      return DASH;
  }
}

/** `13-9` -> `win`/`loss` class helper for the history rows. */
export function outcomeClass(outcome: string): string {
  if (outcome === "win") return "outcome win";
  if (outcome === "loss") return "outcome loss";
  return "outcome";
}

export function initials(value: string): string {
  if (!value) return "?";
  return value.trim().slice(0, 1).toUpperCase();
}

/** Short month/day stamp for match rows (`12 Mar`). */
export function matchDate(unixSeconds: number): string {
  if (!unixSeconds) return "";
  return new Date(unixSeconds * 1000).toLocaleDateString(undefined, {
    day: "numeric",
    month: "short",
  });
}
