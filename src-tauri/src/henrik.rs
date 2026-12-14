//! Optional global search through the community stats API (api.henrikdev.xyz).
//!
//! Valve of this module: Riot's game API resolves PUUID -> Riot ID, never the
//! other way round, so "search any player" needs a third party. The API is
//! free but keyed, so the key is **user supplied**, stored beside the settings
//! and never compiled in, never logged and never sent to the frontend.
//!
//! # Contract
//!
//! * Everything goes through the [`StatsProvider`] trait, so the `--mock` build
//!   swaps in a provider that answers with generated payloads of the same shape.
//! * Replies are cached on disk (account 24 h, rank 15 min, matches 10 min):
//!   opening the same profile twice costs nothing.
//! * `429` is retried **once** after the server's `retry-after` (capped), then
//!   reported as [`ProviderError::RateLimited`] and surfaced in the UI.
//! * Without a key every call short-circuits with [`ProviderError::NotConfigured`]
//!   so the dashboard can explain how to add one instead of failing silently.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::endpoints;
use crate::error::Result as AppResult;
use crate::http::Http;
use crate::util::{json_i64, json_path, read_json_file, unix_now, write_json_file};

/// Where the API key lives (separate file, never the settings payload).
pub const KEY_FILE: &str = "henrik.json";
/// Where the reply cache lives.
pub const CACHE_FILE: &str = "henrik-cache.json";
/// Lifetime of an account resolution.
pub const ACCOUNT_TTL_SECS: i64 = 24 * 60 * 60;
/// Lifetime of a rank lookup.
pub const MMR_TTL_SECS: i64 = 15 * 60;
/// Lifetime of a match list.
pub const MATCHES_TTL_SECS: i64 = 10 * 60;
/// Never sleep longer than this on a `429`, even when the server asks.
pub const MAX_BACKOFF_SECS: u64 = 3;
/// Cache entries kept on disk.
pub const MAX_CACHE_ENTRIES: usize = 200;

/// A boxed future, so the provider trait stays object safe without a
/// dependency (`async fn` in traits is not dyn-compatible).
pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Why a provider call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    /// No API key configured; global search is off.
    NotConfigured,
    /// The account does not exist in that region.
    NotFound,
    /// The key was rejected.
    Unauthorized,
    /// Rate limited even after one backoff.
    RateLimited {
        /// Seconds the server asked us to wait.
        retry_after: u64,
    },
    /// Network or shape failure; the message is for the log, not the UI.
    Transport(String),
}

impl ProviderError {
    /// Stable code the frontend renders next to a human hint.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotConfigured => "no-key",
            Self::NotFound => "not-found",
            Self::Unauthorized => "bad-key",
            Self::RateLimited { .. } => "rate-limited",
            Self::Transport(_) => "transport",
        }
    }
}

/// The three reads a profile page needs.
///
/// Implementations return the raw JSON document so parsing stays in one place
/// ([`crate::players`]) and the mock exercises the exact production path.
pub trait StatsProvider: Send + Sync {
    /// Resolves a Riot ID to an account.
    fn account<'a>(
        &'a self,
        region: &'a str,
        name: &'a str,
        tag: &'a str,
    ) -> BoxFut<'a, ProviderReply>;
    /// Current and peak rank.
    fn mmr<'a>(&'a self, region: &'a str, name: &'a str, tag: &'a str)
        -> BoxFut<'a, ProviderReply>;
    /// Stored matches.
    fn matches<'a>(
        &'a self,
        region: &'a str,
        name: &'a str,
        tag: &'a str,
    ) -> BoxFut<'a, ProviderReply>;
}

/// One provider answer.
pub type ProviderReply = std::result::Result<Value, ProviderError>;

/// Which documents a cache key can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doc {
    /// Account resolution.
    Account,
    /// Rank.
    Mmr,
    /// Stored matches.
    Matches,
}

impl Doc {
    fn label(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::Mmr => "mmr",
            Self::Matches => "matches",
        }
    }

    fn ttl(self) -> i64 {
        match self {
            Self::Account => ACCOUNT_TTL_SECS,
            Self::Mmr => MMR_TTL_SECS,
            Self::Matches => MATCHES_TTL_SECS,
        }
    }
}

/// On-disk reply cache.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ReplyCache {
    /// `doc:region:name#tag` -> (unix seconds, payload).
    pub entries: BTreeMap<String, (i64, Value)>,
}

impl ReplyCache {
    /// Loads the cache, ignoring a corrupt file.
    pub fn load(path: &std::path::Path) -> Self {
        read_json_file(path).unwrap_or_default()
    }

    /// Persists the cache, pruning oldest first.
    pub fn save(&mut self, path: &std::path::Path) {
        if self.entries.len() > MAX_CACHE_ENTRIES {
            let mut by_age: Vec<(String, i64)> = self
                .entries
                .iter()
                .map(|(key, (at, _))| (key.clone(), *at))
                .collect();
            by_age.sort_by_key(|(_, at)| *at);
            let excess = self.entries.len() - MAX_CACHE_ENTRIES;
            for (key, _) in by_age.into_iter().take(excess) {
                self.entries.remove(&key);
            }
        }
        if let Err(err) = write_json_file(path, self) {
            eprintln!("valoradar: stats cache write failed: {err}");
        }
    }

    /// Reads a fresh entry.
    pub fn get(&self, doc: Doc, region: &str, name: &str, tag: &str, now: i64) -> Option<Value> {
        let key = cache_key(doc, region, name, tag);
        let (at, value) = self.entries.get(&key)?;
        (now - at < doc.ttl()).then(|| value.clone())
    }

    /// Stores an entry (the newest read wins).
    pub fn put(&mut self, doc: Doc, region: &str, name: &str, tag: &str, value: Value, now: i64) {
        let key = cache_key(doc, region, name, tag);
        self.entries.insert(key, (now, value));
    }
}

/// Cache key for one document.
pub fn cache_key(doc: Doc, region: &str, name: &str, tag: &str) -> String {
    format!(
        "{}:{}:{}#{}",
        doc.label(),
        region.to_ascii_lowercase(),
        name.to_ascii_lowercase(),
        tag.to_ascii_lowercase()
    )
}

/// Reads the stored key; empty when the user never added one.
pub fn load_key(dir: &std::path::Path) -> String {
    #[derive(Deserialize)]
    struct KeyFile {
        #[serde(default)]
        key: String,
    }
    read_json_file::<KeyFile>(&dir.join(KEY_FILE))
        .map(|file| file.key.trim().to_string())
        .unwrap_or_default()
}

/// Persists the key (empty string clears it).
pub fn save_key(dir: &std::path::Path, key: &str) -> AppResult<()> {
    #[derive(Serialize)]
    struct KeyFile<'a> {
        key: &'a str,
    }
    write_json_file(&dir.join(KEY_FILE), &KeyFile { key: key.trim() })
}

/// True when the key looks like the API's format (`hdev-…`, 36+ chars) but any
/// non-empty value is accepted: the server is the authority, not a regex.
pub fn key_looks_valid(key: &str) -> bool {
    key.trim().len() >= 8 && !key.trim().contains(char::is_whitespace)
}

/// Live provider: one HTTP client, one key, one on-disk cache.
pub struct Henrik<'a> {
    http: &'a Http,
    key: &'a str,
}

impl<'a> Henrik<'a> {
    /// Builds the provider; `key` is the user's stored value.
    pub fn new(http: &'a Http, key: &'a str) -> Self {
        Self { http, key }
    }

    async fn get(&self, path: String) -> ProviderReply {
        if self.key.is_empty() {
            return Err(ProviderError::NotConfigured);
        }
        let headers = [("Authorization", self.key.to_string())];
        let first = self
            .http
            .external_get(endpoints::HENRIK_BASE, &path, &headers)
            .await
            .map_err(|err| ProviderError::Transport(err.kind().to_string()))?;
        let reply = match first.status {
            200..=299 => first,
            429 => {
                // Respect the server's own backoff, but never block the UI for
                // long: one short retry, then report the limit.
                let wait = first.retry_after.unwrap_or(1).clamp(1, MAX_BACKOFF_SECS);
                tokio::time::sleep(Duration::from_secs(wait)).await;
                let second = self
                    .http
                    .external_get(endpoints::HENRIK_BASE, &path, &headers)
                    .await
                    .map_err(|err| ProviderError::Transport(err.kind().to_string()))?;
                if !(200..=299).contains(&second.status) {
                    return Err(ProviderError::RateLimited {
                        retry_after: second.retry_after.unwrap_or(wait),
                    });
                }
                second
            }
            401 | 403 => return Err(ProviderError::Unauthorized),
            404 => return Err(ProviderError::NotFound),
            status => return Err(ProviderError::Transport(format!("http {status}"))),
        };
        // The API wraps every document in `{status, data}`; a `404` inside it is
        // how "no such account" is reported for some endpoints.
        if reply.body.get("status").and_then(Value::as_i64) == Some(404) {
            return Err(ProviderError::NotFound);
        }
        if reply.body.get("data").is_none() {
            return Err(ProviderError::Transport("no data".to_string()));
        }
        Ok(reply.body)
    }
}

impl StatsProvider for Henrik<'_> {
    fn account<'a>(
        &'a self,
        _region: &'a str,
        name: &'a str,
        tag: &'a str,
    ) -> BoxFut<'a, ProviderReply> {
        Box::pin(async move {
            let path = endpoints::henrik_path::account(&url_part(name), &url_part(tag));
            self.get(path).await
        })
    }

    fn mmr<'a>(
        &'a self,
        region: &'a str,
        name: &'a str,
        tag: &'a str,
    ) -> BoxFut<'a, ProviderReply> {
        Box::pin(async move {
            let path = endpoints::henrik_path::mmr(region, &url_part(name), &url_part(tag));
            self.get(path).await
        })
    }

    fn matches<'a>(
        &'a self,
        region: &'a str,
        name: &'a str,
        tag: &'a str,
    ) -> BoxFut<'a, ProviderReply> {
        Box::pin(async move {
            let path =
                endpoints::henrik_path::stored_matches(region, &url_part(name), &url_part(tag));
            self.get(path).await
        })
    }
}

/// Percent-encodes the characters a Riot ID can contain in a path segment.
///
/// A Riot ID may hold spaces and non-ASCII characters; `#` is the separator and
/// must never reach the request.
pub fn url_part(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.trim().bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push_str("%20"),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Dispatches one document read on any provider.
pub async fn call(
    provider: &dyn StatsProvider,
    doc: Doc,
    region: &str,
    name: &str,
    tag: &str,
) -> ProviderReply {
    match doc {
        Doc::Account => provider.account(region, name, tag).await,
        Doc::Mmr => provider.mmr(region, name, tag).await,
        Doc::Matches => provider.matches(region, name, tag).await,
    }
}

/// Reads a cached document without touching the network.
pub fn peek(cache: &ReplyCache, doc: Doc, region: &str, name: &str, tag: &str) -> Option<Value> {
    cache.get(doc, region, name, tag, unix_now())
}

// ---------------------------------------------------------------- parsing ---

/// Parsed account resolution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Account {
    /// PUUID.
    pub puuid: String,
    /// Canonical name (case as Riot stores it).
    pub name: String,
    /// Canonical tag.
    pub tag: String,
    /// Region the account was found in.
    pub region: String,
    /// Card uuid, empty when the document has none.
    pub card: String,
    /// Account level, 0 when hidden.
    pub level: i64,
}

/// Reads `/valorant/v1/account/{name}/{tag}`.
pub fn parse_account(value: &Value) -> Option<Account> {
    let data = value.get("data")?;
    let puuid = json_path(data, &["puuid"])
        .and_then(Value::as_str)
        .or_else(|| json_path(data, &["account", "puuid"]).and_then(Value::as_str))
        .unwrap_or_default()
        .to_string();
    if puuid.is_empty() {
        return None;
    }
    let name = json_path(data, &["name"])
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let tag = json_path(data, &["tag"])
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let region = json_path(data, &["region"])
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    // The card key moved between API versions; accept both spellings.
    let card = json_path(data, &["card", "id"])
        .and_then(Value::as_str)
        .or_else(|| json_path(data, &["card", "small"]).and_then(Value::as_str))
        .unwrap_or_default()
        .to_string();
    Some(Account {
        puuid,
        name,
        tag,
        region,
        card,
        level: json_path(data, &["account_level"])
            .and_then(Value::as_i64)
            .or_else(|| json_i64(data, "account_level"))
            .unwrap_or_default(),
    })
}

/// Parsed rank document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RankDoc {
    /// Tier index (0 = unranked).
    pub tier: i64,
    /// `currenttierpatched`, when present.
    pub tier_name: String,
    /// Rating inside the tier.
    pub rr: i64,
    /// True when the document carried a rating.
    pub rr_known: bool,
    /// Highest tier ever reached.
    pub peak: i64,
    /// Wins this act, when present.
    pub wins: i64,
    /// RR change of the last game, when present.
    pub delta: i64,
    /// True when the document carried a delta.
    pub delta_known: bool,
}

/// Reads `/valorant/v2/mmr/{region}/pc/{name}/{tag}`.
pub fn parse_rank(value: &Value) -> Option<RankDoc> {
    let data = value.get("data")?;
    let current = data.get("current_data").or_else(|| data.get("current"));
    let tier = current
        .and_then(|current| json_i64(current, "currenttier"))
        .filter(|tier| *tier > 0)
        .unwrap_or_default();
    let tier_name = json_path(data, &["current_data", "currenttierpatched"])
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let rr = json_path(data, &["current_data", "ranking_in_tier"])
        .and_then(Value::as_i64)
        .filter(|rr| *rr > 0)
        .unwrap_or_default();
    let rr_known = json_path(data, &["current_data", "ranking_in_tier"])
        .and_then(Value::as_i64)
        .is_some_and(|rr| rr >= 0)
        && tier > 0;
    let peak = json_path(data, &["highest_rank", "tier"])
        .and_then(Value::as_i64)
        .filter(|tier| *tier > 0)
        .unwrap_or(tier);
    let wins = json_path(data, &["by_season"])
        .and_then(|seasons| {
            // The season the current rank belongs to is not named in the
            // document, so take the newest entry that has a win count.
            seasons
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(_, season)| json_i64(season, "wins"))
                .max()
        })
        .unwrap_or_default();
    let delta = json_path(data, &["current_data", "mmr_change_to_last_game"])
        .and_then(Value::as_i64)
        .unwrap_or_default();
    let delta_known = json_path(data, &["current_data", "mmr_change_to_last_game"])
        .and_then(Value::as_i64)
        .is_some();
    Some(RankDoc {
        tier,
        tier_name,
        rr,
        rr_known,
        peak,
        wins,
        delta,
        delta_known,
    })
}

/// Parsed stored match, in the shape the profile rows need.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoredMatch {
    /// Match id.
    pub id: String,
    /// Map display name.
    pub map: String,
    /// Queue id.
    pub queue: String,
    /// Mode display name.
    pub mode: String,
    /// Unix seconds.
    pub started_at: i64,
    /// Agent uuid.
    pub agent_id: String,
    /// Agent name.
    pub agent: String,
    /// Kills.
    pub kills: u32,
    /// Deaths.
    pub deaths: u32,
    /// Assists.
    pub assists: u32,
    /// Headshots.
    pub headshots: u32,
    /// Bodyshots.
    pub bodyshots: u32,
    /// Legshots.
    pub legshots: u32,
    /// True when shot counts were present.
    pub shots_known: bool,
    /// Result, from the team scores.
    pub outcome: crate::stats::Outcome,
    /// `13-9` when the document carries both team scores.
    pub score: String,
    /// Kills per weapon name (empty: the API does not break kills down).
    pub weapons: BTreeMap<String, u32>,
}

/// Reads `/valorant/v1/stored-matches/{region}/{name}/{tag}`.
pub fn parse_stored_matches(value: &Value) -> Vec<StoredMatch> {
    let Some(list) = value.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .map(|entry| {
            let meta = entry.get("meta");
            let stats = entry.get("stats");
            let number = |field: &str| -> u32 {
                stats
                    .and_then(|stats| json_i64(stats, field))
                    .and_then(|value| u32::try_from(value.max(0)).ok())
                    .unwrap_or_default()
            };
            let shots = stats.and_then(|stats| stats.get("shots"));
            let shot = |field: &str| -> u32 {
                shots
                    .and_then(|shots| json_i64(shots, field))
                    .and_then(|value| u32::try_from(value.max(0)).ok())
                    .unwrap_or_default()
            };
            let (headshots, bodyshots, legshots) = (shot("head"), shot("body"), shot("leg"));
            // Team scores live under `teams`, and the player's own side under
            // `stats.team` ("Red" / "Blue"). Deathmatch has neither.
            let red = json_path(entry, &["teams", "red"]).and_then(Value::as_i64);
            let blue = json_path(entry, &["teams", "blue"]).and_then(Value::as_i64);
            let own_team = json_path(entry, &["stats", "team"])
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase();
            let outcome = match (red, blue, own_team.as_str()) {
                (Some(red), Some(blue), "red") if red != blue => {
                    if red > blue {
                        crate::stats::Outcome::Win
                    } else {
                        crate::stats::Outcome::Loss
                    }
                }
                (Some(red), Some(blue), "blue") if red != blue => {
                    if blue > red {
                        crate::stats::Outcome::Win
                    } else {
                        crate::stats::Outcome::Loss
                    }
                }
                _ => crate::stats::Outcome::None,
            };
            let score = match (red, blue, outcome.is_decided()) {
                (Some(red), Some(blue), true) if own_team == "blue" => format!("{blue}-{red}"),
                (Some(red), Some(blue), true) => format!("{red}-{blue}"),
                _ => String::new(),
            };
            StoredMatch {
                id: json_path(entry, &["meta", "id"])
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                map: {
                    let named = json_path(meta.unwrap_or(&Value::Null), &["map", "name"])
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    // Older payloads carry the map as a bare string.
                    named
                        .or_else(|| json_str_field(meta, "map"))
                        .unwrap_or_default()
                },
                queue: json_path(entry, &["meta", "mode_id"])
                    .and_then(Value::as_str)
                    .or_else(|| json_path(entry, &["meta", "queue"]).and_then(Value::as_str))
                    .unwrap_or_default()
                    .to_string(),
                mode: json_path(entry, &["meta", "mode"])
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                started_at: started_at(entry),
                agent_id: json_path(entry, &["stats", "character", "id"])
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                agent: json_path(entry, &["stats", "character", "name"])
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                kills: number("kills"),
                deaths: number("deaths"),
                assists: number("assists"),
                headshots,
                bodyshots,
                legshots,
                shots_known: headshots + bodyshots + legshots > 0,
                outcome,
                score,
                weapons: BTreeMap::new(),
            }
        })
        .filter(|entry| !entry.id.is_empty())
        .collect()
}

fn json_str_field(value: Option<&Value>, field: &str) -> Option<String> {
    value
        .and_then(|value| value.get(field))
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// Match start time, accepting unix seconds, unix millis or an ISO-8601 string.
fn started_at(entry: &Value) -> i64 {
    let raw = entry
        .get("meta")
        .and_then(|meta| meta.get("started_at"))
        .or_else(|| entry.get("meta").and_then(|meta| meta.get("startedAt")))
        .or_else(|| entry.get("started_at"));
    match raw {
        Some(Value::Number(number)) => {
            let value = number.as_i64().unwrap_or_default();
            if value > 1_000_000_000_000 {
                value / 1000
            } else {
                value
            }
        }
        Some(Value::String(text)) => parse_iso_utc(text).unwrap_or_default(),
        _ => 0,
    }
}

/// Minimal `YYYY-MM-DDTHH:MM:SS(.fff)Z` parser (no chrono dependency).
///
/// Returns unix seconds, or `None` when the string is not the expected shape.
pub fn parse_iso_utc(text: &str) -> Option<i64> {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let number =
        |range: std::ops::Range<usize>| -> Option<i64> { text.get(range)?.parse::<i64>().ok() };
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year = number(0..4)?;
    let month = number(5..7)?;
    let day = number(8..10)?;
    let hour = number(11..13)?;
    let minute = number(14..16)?;
    let second = number(17..19)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days since the civil epoch (Howard Hinnant's algorithm).
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keys_are_case_insensitive() {
        let a = cache_key(Doc::Mmr, "EU", "Kinda", "0067");
        let b = cache_key(Doc::Mmr, "eu", "kinda", "0067");
        assert_eq!(a, b);
        assert_eq!(a, "mmr:eu:kinda#0067");
    }

    #[test]
    fn cache_entries_expire_per_document() {
        let mut cache = ReplyCache::default();
        let now = 1_000_000;
        cache.put(Doc::Mmr, "eu", "a", "b", serde_json::json!({"x":1}), now);
        assert!(cache.get(Doc::Mmr, "eu", "a", "b", now + 60).is_some());
        assert!(cache
            .get(Doc::Mmr, "eu", "a", "b", now + MMR_TTL_SECS + 1)
            .is_none());
        // A different document type has its own TTL and its own key.
        assert!(cache.get(Doc::Account, "eu", "a", "b", now + 60).is_none());
    }

    #[test]
    fn url_parts_encode_spaces_and_hashes() {
        assert_eq!(url_part("Kinda Homeless"), "Kinda%20Homeless");
        assert_eq!(url_part("0067"), "0067");
        assert_eq!(url_part("a#b"), "a%23b");
        assert_eq!(url_part("Ünïcode"), "%C3%9Cn%C3%AFcode");
    }

    #[test]
    fn iso_timestamps_parse_without_a_date_library() {
        assert_eq!(parse_iso_utc("2023-11-14T22:13:20Z"), Some(1_700_000_000));
        assert_eq!(
            parse_iso_utc("2023-11-14T22:13:20.123Z"),
            Some(1_700_000_000)
        );
        assert_eq!(parse_iso_utc("not a date"), None);
    }

    #[test]
    fn parses_a_stored_match_document() {
        let value: Value = serde_json::from_str(
            r#"{"status":200,"data":[{"meta":{"id":"m1","map":{"name":"Ascent"},
                "mode":"Competitive","mode_id":"competitive","started_at":"2023-11-14T22:13:20Z"},
                "stats":{"kills":21,"deaths":14,"assists":5,
                         "shots":{"head":8,"body":22,"leg":1},
                         "character":{"id":"jett","name":"Jett"}}}]}"#,
        )
        .unwrap();
        let matches = parse_stored_matches(&value);
        assert_eq!(matches.len(), 1);
        let entry = &matches[0];
        assert_eq!(entry.map, "Ascent");
        assert_eq!(entry.agent, "Jett");
        assert_eq!((entry.kills, entry.deaths, entry.assists), (21, 14, 5));
        assert_eq!(entry.started_at, 1_700_000_000);
        assert!(entry.shots_known);
    }

    #[test]
    fn parses_an_account_document() {
        let value: Value = serde_json::from_str(
            r#"{"status":200,"data":{"puuid":"p-1","name":"Kinda","tag":"0067",
                "region":"eu","account_level":92,"card":{"id":"card-1"}}}"#,
        )
        .unwrap();
        let account = parse_account(&value).expect("account");
        assert_eq!(account.puuid, "p-1");
        assert_eq!(account.region, "eu");
        assert_eq!(account.level, 92);
        assert_eq!(account.card, "card-1");
        assert!(parse_account(&serde_json::json!({"status":404})).is_none());
    }

    #[test]
    fn parses_a_rank_document_with_peak() {
        let value: Value = serde_json::from_str(
            r#"{"status":200,"data":{"current_data":{"currenttier":17,
                "currenttierpatched":"Platinum 3","ranking_in_tier":64,
                "mmr_change_to_last_game":18},
                "highest_rank":{"tier":20,"patched_tier":"Diamond 3"},
                "by_season":{"e9a3":{"wins":12}}}}"#,
        )
        .unwrap();
        let rank = parse_rank(&value).expect("rank");
        assert_eq!(rank.tier, 17);
        assert_eq!(rank.tier_name, "Platinum 3");
        assert_eq!(rank.rr, 64);
        assert_eq!(rank.peak, 20);
        assert_eq!(rank.wins, 12);
        assert!(rank.delta_known);
        assert_eq!(rank.delta, 18);
    }

    #[test]
    fn an_unranked_document_keeps_the_rating_unknown() {
        let value = serde_json::json!({"status":200,"data":{"current_data":{}}});
        let rank = parse_rank(&value).expect("rank");
        assert_eq!(rank.tier, 0);
        assert!(!rank.rr_known);
        assert_eq!(rank.peak, 0);
    }

    #[test]
    fn key_validation_rejects_whitespace() {
        assert!(key_looks_valid("hdev-0123456789abcdef"));
        assert!(!key_looks_valid(""));
        assert!(!key_looks_valid("has space"));
        assert!(!key_looks_valid("short"));
    }
}
