/**
 * Event-driven stores.
 *
 * The Rust engine owns the data; this module only stores it. Two rules keep the
 * UI cheap:
 * 1. A snapshot with an unchanged `revision` is dropped (Rust only bumps the
 *    revision when something actually changed).
 * 2. When the document is hidden (overlay hidden by Rust, dashboard minimised)
 *    notifications are deferred and no React work happens at all.
 *
 * Roster entries are reconciled by reference so `React.memo` rows skip re-render
 * when their player did not change.
 */
import { listen } from "@tauri-apps/api/event";
import { useSyncExternalStore } from "react";
import { getProfile, getSnapshot, setAppActive, PROFILE_EVENT, SNAPSHOT_EVENT } from "./api";
import { loadGameData } from "./gamedata";
import type { ModeInfo, PlayerView, Profile, Snapshot } from "./types";

type Listener = () => void;

/** Competitive defaults, matching the Rust registry's `Default`. */
export const DEFAULT_MODE: ModeInfo = {
  queue: "competitive",
  name: "Competitive",
  ranked: true,
  teamBased: true,
  columns: ["rr", "kd", "winRate", "hs"],
  known: true,
};

export const EMPTY_SNAPSHOT: Snapshot = {
  revision: 0,
  phase: "offline",
  mode: "live",
  note: "starting",
  matchId: "",
  selfPuuid: "",
  selfName: "",
  roster: [],
  fetching: 0,
  gameMode: DEFAULT_MODE,
  updatedAt: 0,
};

export const EMPTY_PROFILE: Profile = {
  puuid: "",
  name: "",
  tag: "",
  level: null,
  rankName: "",
  rankIcon: "",
  rankColor: "#6b7280",
  rankTier: 0,
  rr: null,
  rrDelta: null,
  peakName: "",
  peakTier: 0,
  peakIcon: "",
  peakColor: "#6b7280",
  card: "",
  cardSmall: "",
  agents: [],
  maps: [],
  weapons: [],
  wins: 0,
  kd: null,
  winRate: null,
  hsPct: null,
  rrHistory: [],
  matches: [],
  updatedAt: 0,
  refreshing: false,
  error: "",
};

interface Channel<T> {
  subscribe: (listener: Listener) => () => void;
  get: () => T;
  set: (value: T) => void;
}

/** Notifications parked while the window is hidden. */
const deferred = new Set<() => void>();

function flushDeferred() {
  if (deferred.size === 0) return;
  const pending = [...deferred];
  deferred.clear();
  for (const notify of pending) notify();
}

if (typeof document !== "undefined") {
  document.addEventListener("visibilitychange", () => {
    // The Android engine polls only while the app is in the foreground; the
    // desktop engine ignores this flag.
    void setAppActive(!document.hidden).catch(() => undefined);
    if (!document.hidden) flushDeferred();
  });
  // A webview can mount already hidden (Android background start).
  void setAppActive(!document.hidden).catch(() => undefined);
}

function deliver(notify: () => void) {
  if (typeof document !== "undefined" && document.hidden) {
    deferred.add(notify);
    return;
  }
  notify();
}

function createChannel<T>(initial: T, equals: (a: T, b: T) => boolean): Channel<T> {
  let value = initial;
  const listeners = new Set<Listener>();
  const notify = () => {
    for (const listener of listeners) listener();
  };
  return {
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    get: () => value,
    set(next) {
      if (equals(value, next)) return;
      value = next;
      deliver(notify);
    },
  };
}

const PLAYER_KEYS: (keyof PlayerView)[] = [
  "name",
  "tag",
  "ally",
  "agentId",
  "agent",
  "agentIcon",
  "level",
  "rankTier",
  "rankName",
  "rankIcon",
  "rankColor",
  "peakName",
  "rr",
  "rrDelta",
  "kd",
  "winRate",
  "hsPct",
  "kills",
  "deaths",
  "assists",
  "matches",
  "partyId",
  "known",
  "isSelf",
];

export function samePlayer(a: PlayerView, b: PlayerView): boolean {
  if (a === b) return true;
  if (a.puuid !== b.puuid) return false;
  for (const key of PLAYER_KEYS) {
    if (a[key] !== b[key]) return false;
  }
  return true;
}

/** Reuses previous player objects so memoised rows do not re-render. */
export function reconcile(previous: Snapshot, next: Snapshot): Snapshot {
  if (next.revision === previous.revision) return previous;
  const byId = new Map<string, PlayerView>();
  for (const player of previous.roster) byId.set(player.puuid, player);
  let reused = 0;
  const roster = next.roster.map((player) => {
    const old = byId.get(player.puuid);
    if (old && samePlayer(old, player)) {
      reused += 1;
      return old;
    }
    return player;
  });
  const stableRoster =
    reused === roster.length && roster.length === previous.roster.length
      ? previous.roster
      : roster;
  return { ...next, roster: stableRoster };
}

export const snapshotStore = createChannel<Snapshot>(
  EMPTY_SNAPSHOT,
  (a, b) => a.revision === b.revision,
);

export const profileStore = createChannel<Profile>(
  EMPTY_PROFILE,
  (a, b) =>
    a.updatedAt === b.updatedAt &&
    a.refreshing === b.refreshing &&
    a.error === b.error &&
    a.rr === b.rr &&
    a.matches === b.matches,
);

let started = false;

/** Subscribes to Rust events and performs the single initial read. */
export async function initStores(): Promise<void> {
  if (started) return;
  started = true;

  await listen<Snapshot>(SNAPSHOT_EVENT, (event) => {
    snapshotStore.set(reconcile(snapshotStore.get(), event.payload));
  });
  await listen<Profile>(PROFILE_EVENT, (event) => {
    profileStore.set(event.payload);
  });

  // The static lookup is a one-shot read; it never blocks the first paint and
  // only re-renders the screens that resolve raw ids (agent/map names).
  void loadGameData();

  const [snapshot, profile] = await Promise.all([getSnapshot(), getProfile()]);
  snapshotStore.set(reconcile(snapshotStore.get(), snapshot));
  profileStore.set(profile);
}

export function useSnapshot(): Snapshot {
  return useSyncExternalStore(snapshotStore.subscribe, snapshotStore.get);
}

export function useProfile(): Profile {
  return useSyncExternalStore(profileStore.subscribe, profileStore.get);
}
