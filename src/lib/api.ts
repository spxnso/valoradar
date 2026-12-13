/** Thin typed wrappers over the Rust commands. No network happens here. */
import { invoke } from "@tauri-apps/api/core";
import type {
  Diagnostics,
  DirectoryEntry,
  GameData,
  Meta,
  PlayerProfile,
  Profile,
  Settings,
  Snapshot,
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

/** Event names emitted by the Rust side. */
export const SNAPSHOT_EVENT = "valoradar://snapshot";
export const PROFILE_EVENT = "valoradar://profile";
/**
 * Rust drives the hold-to-look panel: `true` while the scoreboard key is down,
 * `false` the moment it is released. The window is hidden after the fade.
 */
export const OVERLAY_VISIBILITY_EVENT = "valoradar://overlay-visibility";
