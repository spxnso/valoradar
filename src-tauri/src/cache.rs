//! Persistent per-PUUID cache.
//!
//! Stats are expensive (several remote calls per player), so results are kept in
//! memory for the session and mirrored to a single small JSON file in the app
//! data directory. Re-encountering a player costs zero requests until the TTL
//! expires; the file is written atomically at most every
//! [`crate::shared::CACHE_FLUSH_INTERVAL_SECS`] seconds and on shutdown.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::stats::{RankInfo, RecentStats};
use crate::util::{read_json_file, write_json_file};

/// Cache file schema; bump when the shape changes.
///
/// v2: `RankInfo` gained `rr_known` / `delta_known` / `queue` and `MatchRow`
/// gained nullable `hs_pct` / `rr_delta` plus `map_id` / `agent_id`.
/// Old files are dropped instead of half-migrated: the cache is a convenience,
/// and a stale entry must never resurface a `0` the UI would show as a real
/// number — or a blank agent the payload actually named.
const SCHEMA: u32 = 2;
/// Rank data stays valid for two hours.
pub const RANK_TTL_SECS: i64 = 2 * 60 * 60;
/// Recent-match aggregates stay valid for six hours.
pub const RECENT_TTL_SECS: i64 = 6 * 60 * 60;
/// Entries not touched for this long are dropped on flush.
pub const ENTRY_TTL_SECS: i64 = 14 * 24 * 60 * 60;
/// Hard cap so the file cannot grow without bound.
pub const MAX_ENTRIES: usize = 2_000;

/// Everything cached for one player.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CachedPlayer {
    /// Riot ID name.
    pub name: String,
    /// Riot ID tag.
    pub tag: String,
    /// Last known rank.
    pub rank: Option<RankInfo>,
    /// Last known recent-performance aggregate.
    pub recent: Option<RecentStats>,
    /// Unix seconds when `rank` was fetched.
    pub rank_at: i64,
    /// Unix seconds when `recent` was fetched.
    pub recent_at: i64,
    /// Unix seconds of the last update of any field.
    pub updated_at: i64,
}

impl CachedPlayer {
    /// True when the rank block is usable at `now`.
    pub fn rank_fresh(&self, now: i64) -> bool {
        self.rank.is_some() && now.saturating_sub(self.rank_at) < RANK_TTL_SECS
    }

    /// True when the recent-performance block is usable at `now`.
    ///
    /// A zero-match aggregate is never usable: it means the history lookup came
    /// back empty (an endpoint change, a transient error, or a player with no
    /// detail records yet), and treating it as fresh would pin the row to dashes
    /// for the whole TTL.
    pub fn recent_fresh(&self, now: i64) -> bool {
        self.recent
            .as_ref()
            .is_some_and(|recent| !recent.is_empty())
            && now.saturating_sub(self.recent_at) < RECENT_TTL_SECS
    }

    /// Account level, 0 when unknown.
    pub fn level(&self) -> i64 {
        self.rank.as_ref().map_or(0, |rank| rank.level)
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct CacheFile {
    schema: u32,
    players: HashMap<String, CachedPlayer>,
}

/// Thread-safe player cache backed by a JSON file.
pub struct Cache {
    path: PathBuf,
    entries: RwLock<HashMap<String, CachedPlayer>>,
    dirty: AtomicBool,
}

impl Cache {
    /// Loads the cache from disk, silently starting empty when it is missing or
    /// corrupt (a stale cache must never block startup).
    pub fn load(path: PathBuf) -> Self {
        let entries = read_json_file::<CacheFile>(&path)
            .filter(|file| file.schema == SCHEMA)
            .map(|file| file.players)
            .unwrap_or_default();
        Self {
            path,
            entries: RwLock::new(entries),
            dirty: AtomicBool::new(false),
        }
    }

    /// Path of the backing file (used by diagnostics and tests).
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Number of cached players.
    pub fn len(&self) -> usize {
        self.entries.read().map(|map| map.len()).unwrap_or(0)
    }

    /// True when nothing is cached.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Snapshot of one entry.
    pub fn get(&self, puuid: &str) -> Option<CachedPlayer> {
        self.entries
            .read()
            .ok()
            .and_then(|map| map.get(puuid).cloned())
    }

    /// Fresh rank for a player, if cached.
    pub fn fresh_rank(&self, puuid: &str, now: i64) -> Option<RankInfo> {
        self.get(puuid)
            .filter(|entry| entry.rank_fresh(now))
            .and_then(|entry| entry.rank)
    }

    /// Fresh recent-performance aggregate for a player, if cached.
    pub fn fresh_recent(&self, puuid: &str, now: i64) -> Option<RecentStats> {
        self.get(puuid)
            .filter(|entry| entry.recent_fresh(now))
            .and_then(|entry| entry.recent)
    }

    /// Stores rank data.
    pub fn put_rank(&self, puuid: &str, rank: RankInfo, now: i64) {
        self.mutate(
            puuid,
            |entry| {
                entry.rank = Some(rank);
                entry.rank_at = now;
            },
            now,
        );
    }

    /// Stores recent-performance data.
    pub fn put_recent(&self, puuid: &str, recent: RecentStats, now: i64) {
        self.mutate(
            puuid,
            |entry| {
                entry.recent = Some(recent);
                entry.recent_at = now;
            },
            now,
        );
    }

    /// Stores a resolved Riot ID.
    pub fn put_name(&self, puuid: &str, name: &str, tag: &str, now: i64) {
        self.mutate(
            puuid,
            |entry| {
                entry.name = name.to_string();
                entry.tag = tag.to_string();
            },
            now,
        );
    }

    /// Stores several resolved Riot IDs at once.
    pub fn put_names(&self, names: &HashMap<String, (String, String)>, now: i64) {
        if let Ok(mut map) = self.entries.write() {
            for (puuid, (name, tag)) in names {
                let entry = map.entry(puuid.clone()).or_default();
                entry.name.clone_from(name);
                entry.tag.clone_from(tag);
                entry.updated_at = now;
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    fn mutate(&self, puuid: &str, apply: impl FnOnce(&mut CachedPlayer), now: i64) {
        let Ok(mut map) = self.entries.write() else {
            return;
        };
        let entry = map.entry(puuid.to_string()).or_default();
        apply(entry);
        entry.updated_at = now;
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// Every cached player, for the Riot ID search.
    ///
    /// Cloned on demand: the directory is only read when the user opens the
    /// search, never on a poll.
    pub fn entries(&self) -> Vec<(String, CachedPlayer)> {
        let entries = self
            .entries
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        entries
            .iter()
            .map(|(puuid, entry)| (puuid.clone(), entry.clone()))
            .collect()
    }

    /// True when memory changed since the last flush.
    pub fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Relaxed)
    }

    /// Writes the cache to disk if it changed. Prunes expired entries and caps
    /// the total count so the file stays small.
    pub fn flush(&self, now: i64) -> Result<()> {
        if !self.is_dirty() {
            return Ok(());
        }
        let players = {
            let Ok(mut map) = self.entries.write() else {
                return Ok(());
            };
            map.retain(|_, entry| now.saturating_sub(entry.updated_at) < ENTRY_TTL_SECS);
            if map.len() > MAX_ENTRIES {
                let mut ordered: Vec<(String, i64)> = map
                    .iter()
                    .map(|(puuid, entry)| (puuid.clone(), entry.updated_at))
                    .collect();
                ordered.sort_by_key(|entry| std::cmp::Reverse(entry.1));
                for (puuid, _) in ordered.into_iter().skip(MAX_ENTRIES) {
                    map.remove(&puuid);
                }
            }
            map.clone()
        };
        write_json_file(
            &self.path,
            &CacheFile {
                schema: SCHEMA,
                players,
            },
        )?;
        self.dirty.store(false, Ordering::Relaxed);
        Ok(())
    }

    /// Marks the cache dirty, forcing the next flush to write (used by tests).
    #[cfg(test)]
    fn force_dirty(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::unix_now;

    fn temp_path(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("valoradar-cache-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("players.json")
    }

    fn sample_rank() -> RankInfo {
        RankInfo {
            tier: 16,
            rr: 42,
            rr_known: true,
            delta: 18,
            delta_known: true,
            peak: 18,
            wins: 25,
            level: 210,
            queue: "competitive".to_string(),
        }
    }

    #[test]
    fn stores_and_reports_fresh_entries() {
        let now = unix_now();
        let cache = Cache::load(temp_path("fresh"));
        assert!(cache.is_empty());
        cache.put_rank("p1", sample_rank(), now);
        cache.put_recent(
            "p1",
            RecentStats {
                matches: 5,
                wins: 3,
                losses: 2,
                kills: 80,
                deaths: 60,
                ..RecentStats::default()
            },
            now,
        );

        let rank = cache.fresh_rank("p1", now).expect("rank cached");
        assert_eq!(rank.tier, 16);
        assert!(cache.fresh_rank("p1", now + RANK_TTL_SECS + 1).is_none());

        let recent = cache.fresh_recent("p1", now).expect("recent cached");
        assert_eq!(recent.wins, 3);
        assert!(cache
            .fresh_recent("p1", now + RECENT_TTL_SECS + 1)
            .is_none());

        assert!(cache.get("unknown").is_none());
    }

    #[test]
    fn empty_recent_aggregate_is_not_treated_as_fresh() {
        let now = unix_now();
        let cache = Cache::load(temp_path("empty-recent"));
        cache.put_recent("p1", RecentStats::default(), now);
        assert!(
            cache.fresh_recent("p1", now).is_none(),
            "a zero-match aggregate must be retried, not cached for six hours"
        );
    }

    #[test]
    fn flush_persists_and_reloads() {
        let path = temp_path("persist");
        std::fs::remove_file(&path).ok();
        let now = unix_now();
        {
            let cache = Cache::load(path.clone());
            assert!(!cache.is_dirty());
            cache.put_rank("p1", sample_rank(), now);
            cache.put_name("p1", "Name", "EUW", now);
            assert!(cache.is_dirty());
            cache.flush(now).unwrap();
            assert!(!cache.is_dirty());
        }
        let reloaded = Cache::load(path);
        assert_eq!(reloaded.len(), 1);
        let entry = reloaded.get("p1").unwrap();
        assert_eq!(entry.name, "Name");
        assert_eq!(entry.level(), 210);
    }

    #[test]
    fn corrupt_or_foreign_cache_files_are_ignored() {
        let path = temp_path("corrupt");
        std::fs::write(&path, b"{not json").unwrap();
        assert!(Cache::load(path.clone()).is_empty());
        std::fs::write(&path, br#"{"schema":999,"players":{"x":{}}}"#).unwrap();
        assert!(Cache::load(path).is_empty());
    }

    #[test]
    fn flush_prunes_expired_entries() {
        let path = temp_path("prune");
        std::fs::remove_file(&path).ok();
        let now = unix_now();
        let cache = Cache::load(path.clone());
        cache.put_rank("old", sample_rank(), now - ENTRY_TTL_SECS - 10);
        cache.put_rank("new", sample_rank(), now);
        cache.flush(now).unwrap();
        let reloaded = Cache::load(path);
        assert_eq!(reloaded.len(), 1);
        assert!(reloaded.get("new").is_some());
        assert!(reloaded.get("old").is_none());
    }

    #[test]
    fn flush_respects_the_entry_cap() {
        let path = temp_path("cap");
        std::fs::remove_file(&path).ok();
        let now = unix_now();
        let cache = Cache::load(path.clone());
        for index in 0..(MAX_ENTRIES + 5) {
            cache.put_rank(&format!("p{index}"), sample_rank(), now + index as i64);
        }
        cache.flush(now + MAX_ENTRIES as i64 + 5).unwrap();
        assert!(Cache::load(path).len() <= MAX_ENTRIES);
    }

    #[test]
    fn names_are_stored_in_bulk() {
        let cache = Cache::load(temp_path("names"));
        let mut names = HashMap::new();
        names.insert("a".to_string(), ("Ana".to_string(), "EUW".to_string()));
        names.insert("b".to_string(), ("Bob".to_string(), "NA1".to_string()));
        cache.put_names(&names, unix_now());
        assert_eq!(cache.get("a").unwrap().name, "Ana");
        assert_eq!(cache.get("b").unwrap().tag, "NA1");
    }

    #[test]
    fn forced_flush_without_changes_is_a_noop() {
        let path = temp_path("noop");
        std::fs::remove_file(&path).ok();
        let cache = Cache::load(path.clone());
        cache.force_dirty();
        cache.flush(unix_now()).unwrap();
        assert!(path.exists());
    }
}
