/**
 * The frontend half of the shared game-data lookup.
 *
 * Rust fetches `valorant-api.com/v1/{agents,maps,competitivetiers}` once, caches
 * it on disk and hands the frontend a map keyed by *every* alias Riot uses
 * (uuid, lowercased uuid, blueprint path, display name). This module loads that
 * payload once, keeps it in memory and exposes the small resolvers the UI needs.
 *
 * No component is allowed to render "unknown" while a mapping exists: call
 * `agentOf` / `mapOf` / `tierOf` and only fall back when the lookup is empty.
 */
import { useSyncExternalStore } from "react";
import { getGameData } from "./api";
import type { AgentRef, GameData, MapRef, ModeInfo, Tier, WeaponRef } from "./types";

const EMPTY: GameData = { agents: {}, maps: {}, weapons: {}, tiers: [], modes: [] };

let data: GameData = EMPTY;
let started = false;
let loaded = false;
const listeners = new Set<() => void>();

function emit() {
  for (const listener of listeners) listener();
}

/** Normalises exactly like the Rust `gamedata::key` (paths, casing, spaces). */
export function key(raw: string): string {
  if (!raw) return "";
  let value = raw.trim().toLowerCase();
  const slash = value.lastIndexOf("/");
  if (slash >= 0) value = value.slice(slash + 1);
  const dot = value.indexOf(".");
  if (dot > 0) value = value.slice(0, dot);
  return value.replace(/\s+/g, " ").trim();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * Loads the lookup once per process. Safe to call from every screen: the second
 * call returns immediately, and a failure simply leaves the empty payload in
 * place (the UI then shows dashes instead of names).
 */
export function loadGameData(): Promise<GameData> {
  if (started) return Promise.resolve(data);
  started = true;
  return getGameData()
    .then((payload) => {
      data = payload ?? EMPTY;
      loaded = true;
      emit();
      return data;
    })
    .catch(() => {
      // Keep the empty payload, but allow a later retry (e.g. after the game
      // client came online) instead of caching the failure forever.
      started = false;
      return data;
    });
}

export function gameData(): GameData {
  return data;
}

export function gameDataReady(): boolean {
  return loaded;
}

/** React binding; starts the single load on first use. */
export function useGameData(): GameData {
  return useSyncExternalStore(subscribe, gameData);
}

function lookup<T>(table: Record<string, T>, alias: string): T | null {
  if (!alias) return null;
  const direct = table[alias];
  if (direct) return direct;
  const normalised = key(alias);
  if (!normalised) return null;
  return table[normalised] ?? null;
}

/** Agent by uuid, blueprint path or display name. */
export function agentOf(source: GameData, alias: string): AgentRef | null {
  return lookup(source.agents, alias);
}

/** Map by uuid, blueprint path or display name. */
export function mapOf(source: GameData, alias: string): MapRef | null {
  return lookup(source.maps, alias);
}

/** Weapon by uuid or display name; defensive against older payloads. */
export function weaponOf(source: GameData, alias: string): WeaponRef | null {
  return lookup(source.weapons ?? {}, alias);
}

/** Tier from the ladder, or `null` when the ladder is not loaded yet. */
export function tierOf(source: GameData, tier: number): Tier | null {
  if (!source.tiers.length) return null;
  return source.tiers.find((entry) => entry.tier === tier) ?? null;
}

/** Mode from the registry, by canonical queue id. */
export function modeOf(source: GameData, queue: string): ModeInfo | null {
  if (!queue) return null;
  return source.modes.find((mode) => mode.queue === queue) ?? null;
}

/** Best display name for a raw agent id, with an explicit empty fallback. */
export function agentNameOf(source: GameData, alias: string, fallback = ""): string {
  return agentOf(source, alias)?.name || fallback;
}

/** Best display name for a raw map id, with an explicit empty fallback. */
export function mapNameOf(source: GameData, alias: string, fallback = ""): string {
  return mapOf(source, alias)?.name || fallback;
}

/**
 * Map name for a match row: prefer the shared lookup (which understands the
 * blueprint paths Riot now sends) and only then the name Rust already stored.
 */
export function mapLabel(
  source: GameData,
  mapId: string,
  fallback = "",
): string {
  return mapOf(source, mapId)?.name || fallback;
}

/** Splash art for a match row, same precedence as `mapLabel`. */
export function mapArt(
  source: GameData,
  mapId: string,
  fallback = "",
): string {
  return mapOf(source, mapId)?.splash || fallback;
}
