/**
 * Types mirroring the Rust payloads (serde camelCase).
 *
 * Every statistic that Riot can fail to report is `number | null` on purpose:
 * a missing value renders as a muted dash, never as `0`.
 */

export type Phase = "offline" | "menu" | "agent_select" | "in_match";

/** One numeric column after the player name, decided by the mode registry. */
export type StatColumn =
  | "rr"
  | "level"
  | "kd"
  | "winRate"
  | "hs"
  | "kills"
  | "peak"
  | "placement";

/** Resolved game mode: label, ranking and which columns apply. */
export interface ModeInfo {
  queue: string;
  name: string;
  ranked: boolean;
  teamBased: boolean;
  columns: StatColumn[];
  /** False for a queue id the Rust registry does not know yet. */
  known: boolean;
}

export interface PlayerView {
  puuid: string;
  name: string;
  tag: string;
  incognito: boolean;
  ally: boolean;
  agentId: string;
  agent: string;
  agentIcon: string;
  level: number | null;
  rankTier: number;
  rankName: string;
  rankIcon: string;
  rankColor: string;
  peakName: string;
  peakTier: number;
  peakIcon: string;
  peakColor: string;
  rr: number | null;
  rrDelta: number | null;
  kd: number | null;
  winRate: number | null;
  hsPct: number | null;
  kills: number;
  deaths: number;
  assists: number;
  matches: number;
  partyId: string;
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
  gameMode: ModeInfo;
  updatedAt: number;
}

export interface RrPoint {
  matchId: string;
  tier: number;
  rr: number;
  delta: number;
  at: number;
  queue: string;
}

/** `win` / `loss` / `none` for modes without a winner. */
export type Outcome = "win" | "loss" | "none";

export interface MatchRow {
  matchId: string;
  mapId: string;
  map: string;
  mapSplash: string;
  queue: string;
  mode: string;
  agentId: string;
  agent: string;
  agentIcon: string;
  outcome: Outcome;
  kills: number;
  deaths: number;
  assists: number;
  kd: number;
  hsPct: number | null;
  score: string;
  startedAt: number;
  rrDelta: number | null;
  rankTier: number;
  /** Kills per weapon uuid in this match; empty for community-API rows. */
  weapons: Record<string, number>;
}

export interface Profile {
  puuid: string;
  name: string;
  tag: string;
  level: number | null;
  rankName: string;
  rankIcon: string;
  rankColor: string;
  rankTier: number;
  rr: number | null;
  rrDelta: number | null;
  peakName: string;
  peakTier: number;
  peakIcon: string;
  peakColor: string;
  /** Player card hero art (the wide art). */
  card: string;
  /** Player card avatar (the small art). */
  cardSmall: string;
  agents: AgentStat[];
  maps: MapStat[];
  weapons: WeaponStat[];
  wins: number;
  kd: number | null;
  winRate: number | null;
  hsPct: number | null;
  rrHistory: RrPoint[];
  matches: MatchRow[];
  updatedAt: number;
  refreshing: boolean;
  error: string;
}

export interface AgentStat {
  agentId: string;
  name: string;
  icon: string;
  matches: number;
  kd: number | null;
  winRate: number | null;
  hsPct: number | null;
}

export interface MapStat {
  mapId: string;
  name: string;
  splash: string;
  matches: number;
  winRate: number | null;
}

/** Per-weapon roll-up: kills and the share of all kills. */
export interface WeaponStat {
  weaponId: string;
  name: string;
  icon: string;
  kills: number;
  share: number;
}

/** Another player's page: same shape as the own profile plus roll-ups. */
export interface PlayerProfile {
  puuid: string;
  name: string;
  tag: string;
  level: number | null;
  rankTier: number;
  rankName: string;
  rankIcon: string;
  rankColor: string;
  peakName: string;
  peakTier: number;
  peakIcon: string;
  peakColor: string;
  rr: number | null;
  rrDelta: number | null;
  wins: number;
  kd: number | null;
  winRate: number | null;
  hsPct: number | null;
  sample: number;
  rrHistory: RrPoint[];
  recentMatches: MatchRow[];
  agents: AgentStat[];
  maps: MapStat[];
  weapons: WeaponStat[];
  /** Player card avatar URL. */
  card: string;
  /** Player card hero art URL. */
  cardWide: string;
  /** `riot` for the local pipeline, `community` for the keyed API. */
  source: string;
  region: string;
  updatedAt: number;
  isSelf: boolean;
}

/** One player row of a match page. */
export interface MatchPlayer {
  puuid: string;
  name: string;
  tag: string;
  incognito: boolean;
  agentId: string;
  agent: string;
  agentIcon: string;
  card: string;
  rankTier: number;
  rankName: string;
  rankIcon: string;
  rankColor: string;
  level: number | null;
  kills: number;
  deaths: number;
  assists: number;
  kd: number;
  hsPct: number | null;
  acs: number | null;
  damage: number | null;
  isSelf: boolean;
}

/** One team column of a match page. */
export interface MatchTeam {
  teamId: string;
  title: string;
  won: boolean;
  rounds: number;
  ally: boolean;
  players: MatchPlayer[];
}

/** A finished match, every player of both teams. */
export interface MatchView {
  matchId: string;
  mapId: string;
  map: string;
  splash: string;
  queue: string;
  mode: string;
  startedAt: number;
  outcome: Outcome;
  score: string;
  ranked: boolean;
  teams: MatchTeam[];
  fetchedAt: number;
}

/** One row of the Riot ID search. */
export interface DirectoryEntry {
  puuid: string;
  name: string;
  tag: string;
  rankTier: number;
  seenAt: number;
  isSelf: boolean;
}

export interface Tier {
  tier: number;
  name: string;
  icon: string;
  color: string;
}

export interface AgentRef {
  uuid: string;
  name: string;
  icon: string;
}

export interface MapRef {
  name: string;
  splash: string;
}

export interface WeaponRef {
  name: string;
  icon: string;
}

/**
 * Static lookup handed over once at startup. Keys combine every alias Riot
 * uses (uuid, blueprint path, display name), so resolution is one map read.
 */
export interface GameData {
  agents: Record<string, AgentRef>;
  maps: Record<string, MapRef>;
  weapons: Record<string, WeaponRef>;
  tiers: Tier[];
  modes: ModeInfo[];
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
  hotkey: string;
  overlayVisible: boolean;
  /** True while the game window has the foreground; the overlay only shows then. */
  gameFocused: boolean;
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
  /** True when a community-API key is stored (global search is on). */
  henrikConfigured: boolean;
  /** Credential source: `lockfile` (desktop) or `rso` (Android). */
  authMethod: string;
  /** True when an RSO client config is stored (sign-in is possible). */
  rsoConfigured: boolean;
}

/* ---------------------------------------------------------------- updates */

/** Update state as Rust reports it; the frontend never sees a URL. */
export interface UpdateStatus {
  /** False on mobile: those builds update through the distributing store. */
  supported: boolean;
  available: boolean;
  currentVersion: string;
  version: string | null;
  notes: string | null;
  date: string | null;
}

/** Download progress while an update installs. */
export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

/* ----------------------------------------------------------------- store */

/** One storefront card. `price` is 0 when Riot sent no cost (render a dash). */
export interface StoreItem {
  id: string;
  name: string;
  icon: string;
  price: number;
  /** Pre-discount price; 0 when there is no discount. */
  basePrice: number;
  /** Discount percentage; 0 when there is none. */
  discount: number;
  owned: boolean;
}

/** The featured bundle of the current rotation. */
export interface StoreBundle {
  id: string;
  name: string;
  icon: string;
  price: number;
  basePrice: number;
  discount: number;
  items: number;
  owned: number;
}

/**
 * Everything the store page renders. `nightMarket` is empty outside an event,
 * and the page then hides the section entirely rather than showing an empty
 * shell.
 */
export interface StoreView {
  offers: StoreItem[];
  bundle: StoreBundle | null;
  /** Unix seconds when the featured bundle leaves the store (0 when none). */
  bundleEndsAt: number;
  nightMarket: StoreItem[];
  /** Unix seconds when the Night Market closes (0 when absent). */
  nightMarketEndsAt: number;
  /** Unix seconds when the daily offers rotate. */
  expiresAt: number;
  fetchedAt: number;
  ownedCount: number;
  note: string;
}
