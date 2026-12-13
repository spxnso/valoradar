/** Small formatting helpers (kept dependency-free on purpose). */

export function riotId(name: string, tag: string): string {
  if (!name) return "Unknown";
  return tag ? `${name}#${tag}` : name;
}

export function percent(value: number): string {
  return `${value.toFixed(0)}%`;
}

export function ratio(value: number): string {
  return value.toFixed(1);
}

export function rankLabel(rankName: string, rr: number, known: boolean): string {
  if (!known) return "Unknown";
  if (!rankName || rankName === "Unranked") return "Unranked";
  return `${rankName} · ${rr} RR`;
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

export function deltaLabel(delta: number): string {
  if (!delta) return "0";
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

/** `13-9` -> `win`/`loss` class helper for the history rows. */
export function outcomeClass(won: boolean): string {
  return won ? "outcome win" : "outcome loss";
}

export function initials(value: string): string {
  if (!value) return "?";
  return value.trim().slice(0, 1).toUpperCase();
}
