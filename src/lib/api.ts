/** Thin typed wrappers over the Rust commands. No network happens here. */
import { invoke } from "@tauri-apps/api/core";
import type {
  Diagnostics,
  DirectoryEntry,
  GameData,
  MatchView,
  Meta,
  PlayerProfile,
  Profile,
  Settings,
  Snapshot,
  StoreView,
} from "./types";

export const getSnapshot = () => invoke<Snapshot>("get_snapshot");
export const getProfile = () => invoke<Profile>("get_profile");
export const refreshProfile = () => invoke<Profile>("refresh_profile");
export const getSettings = () => invoke<Settings>("get_settings");
export const setSettings = (settings: Settings) =>
  invoke<Settings>("set_settings", { settings });
export const getMeta = () => invoke<Meta>("get_meta");
export const getDiagnostics = () => invoke<Diagnostics>("get_diagnostics");
export const flushCache = () => invoke<void>("flush_cache");
export const hideOverlay = () => invoke<void>("hide_overlay");
/** Pulled on mount: the visibility event is a one-shot and can be missed. */
export const getOverlayVisible = () => invoke<boolean>("get_overlay_visible");
/** Persists where the user dragged the panel (Rust reads the window position). */
export const saveOverlayPosition = () => invoke<void>("save_overlay_position");

/** Static agent/map/tier lookup, fetched once by Rust and cached on disk. */
export const getGameData = () => invoke<GameData>("get_game_data");
/** One player's full page, built from the same read-only endpoints. */
export const getPlayerProfile = (puuid: string) =>
  invoke<PlayerProfile>("get_player_profile", { puuid });
/** Local directory search by Riot ID (name or `name#tag`). */
export const searchPlayers = (query: string) =>
  invoke<DirectoryEntry[]>("search_players", { query });

/** One finished match: both teams and every player. */
export const getMatch = (matchId: string) =>
  invoke<MatchView>("get_match", { matchId });

/**
 * Global lookup by Riot ID, scoped to a region. Rejects with a stable code:
 * `no-key`, `not-found`, `bad-key`, `rate-limited`, `transport`.
 */
export const lookupPlayer = (region: string, name: string, tag: string) =>
  invoke<PlayerProfile>("lookup_player", { region, name, tag });

/**
 * Storefront for the current rotation. Cached in Rust until Riot's own
 * rotation timer runs out; `force` re-fetches (the Refresh button).
 */
export const getStore = (force = false) => invoke<StoreView>("get_store", { force });

/** Stores (or clears) the optional community-API key. */
export const setApiKey = (key: string) => invoke<Meta>("set_api_key", { key });

/** Event names emitted by the Rust side. */
export const SNAPSHOT_EVENT = "valoradar://snapshot";
export const PROFILE_EVENT = "valoradar://profile";
/**
 * Rust drives the hold-to-look panel: `true` while the scoreboard key is down,
 * `false` the moment it is released. The window is hidden after the fade.
 */
export const OVERLAY_VISIBILITY_EVENT = "valoradar://overlay-visibility";
