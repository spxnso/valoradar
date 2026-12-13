/** Types mirroring the Rust snapshot/profile payloads (serde camelCase). */

export type Phase = "offline" | "menu" | "agent_select" | "in_match";

export interface PlayerView {
  puuid: string;
  name: string;
  tag: string;
  incognito: boolean;
  ally: boolean;
  agent: string;
  agentIcon: string;
  level: number;
  rankTier: number;
  rankName: string;
  rankIcon: string;
  rankColor: string;
  peakName: string;
  rr: number;
  rrDelta: number;
  kd: number;
  winRate: number;
  hsPct: number;
  kills: number;
  deaths: number;
  assists: number;
  matches: number;
  known: boolean;
  isSelf: boolean;
}

export interface Snapshot {
  revision: number;
  phase: Phase;
  mode: string;
  note: string;
  matchId: string;
  selfPuuid: string;
  selfName: string;
  roster: PlayerView[];
  fetching: number;
  updatedAt: number;
}

export interface RrPoint {
  matchId: string;
  tier: number;
  rr: number;
  delta: number;
  at: number;
}

export interface MatchRow {
  matchId: string;
  map: string;
  queue: string;
  agent: string;
  agentIcon: string;
  won: boolean;
  kills: number;
  deaths: number;
  assists: number;
  kd: number;
  hsPct: number;
  score: string;
  startedAt: number;
  rrDelta: number;
  rankTier: number;
}

export interface Profile {
  puuid: string;
  name: string;
  tag: string;
  level: number;
  rankName: string;
  rankIcon: string;
  rankColor: string;
  rankTier: number;
  rr: number;
  rrDelta: number;
  peakName: string;
  wins: number;
  kd: number;
  winRate: number;
  hsPct: number;
  rrHistory: RrPoint[];
  matches: MatchRow[];
  updatedAt: number;
  refreshing: boolean;
  error: string;
}

export interface Settings {
  region: string;
  overlayEnabled: boolean;
  overlayClickThrough: boolean;
  /** Key held down to show the overlay (the game's scoreboard key). */
  overlayHotkey: string;
  onboarded: boolean;
  deepStats: boolean;
  /** Distance of the panel from the top of the screen, in CSS px. */
  overlayTop: number;
  /** Distance of the panel from the right edge of the screen, in CSS px. */
  overlayRight: number;
  pollMenuMs: number;
  pollAgentSelectMs: number;
  pollMatchMs: number;
}

export interface Diagnostics {
  mode: string;
  phase: Phase;
  requests: number;
  cacheEntries: number;
  assetsReady: boolean;
  clientVersion: string;
  note: string;
  pollMs: number;
  uptimeSecs: number;
  /** Scoreboard key the overlay is bound to. */
  hotkey: string;
  /** True while the panel is on screen. */
  overlayVisible: boolean;
  assetErrors: string[];
}

export interface RegionOption {
  id: string;
  label: string;
}

export interface Meta {
  regions: RegionOption[];
  region: string;
  mode: string;
  version: string;
}
