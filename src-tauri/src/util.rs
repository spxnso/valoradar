//! Small shared helpers: clock, atomic file writes, tolerant JSON accessors.
//!
//! The JSON accessors never panic: a missing or wrongly typed field yields
//! `None`/`0`, which callers render as "unknown" instead of failing.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::error::{Error, Result};

/// Seconds since the Unix epoch.
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

/// Milliseconds since the Unix epoch (used for Riot `GameStartTime` fields).
pub fn unix_now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// Writes `bytes` to `path` via a temporary file + rename so a crash mid-write
/// cannot truncate the previous cache.
///
/// The temporary name is unique per write: two settings saves can land at the
/// same time (a toggle and a spin field), and a shared `.tmp` name made the
/// second rename lose its source file.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        std::fs::remove_file(&tmp).ok();
        return Err(err);
    }
    Ok(())
}

/// Reads and deserialises a JSON file, returning `None` when absent or corrupt.
pub fn read_json_file<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Serialises `value` as pretty JSON and writes it atomically.
pub fn write_json_file<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    atomic_write(path, &bytes)?;
    Ok(())
}

/// String field, trimmed; empty strings become `None`.
pub fn json_str(value: &Value, field: &str) -> Option<String> {
    value
        .get(field)
        .and_then(deep_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Number field accepting numbers and numeric strings.
pub fn json_i64(value: &Value, field: &str) -> Option<i64> {
    match value.get(field) {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().filter(|f| f.is_finite()).map(|f| f as i64)),
        Some(Value::String(text)) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// Float field accepting numbers and numeric strings.
pub fn json_f64(value: &Value, field: &str) -> Option<f64> {
    match value.get(field) {
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::String(text)) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// Boolean field; strings `"true"`/`"1"` are accepted.
pub fn json_bool(value: &Value, field: &str) -> bool {
    match value.get(field) {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => text == "true" || text == "1",
        Some(Value::Number(number)) => number.as_u64().is_some_and(|n| n != 0),
        _ => false,
    }
}

/// Nested object accessor that tolerates missing parents.
pub fn json_path<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    Some(current)
}

fn deep_str(value: &Value) -> Option<&str> {
    value.as_str()
}

/// Clamps a poll interval into the supported range.
pub fn clamp_interval_ms(value: u64) -> u64 {
    value.clamp(2_000, 60_000)
}

/// Formats a float for display with one decimal, `0.0` for invalid values.
pub fn round_one(value: f64) -> f64 {
    if value.is_finite() {
        (value * 10.0).round() / 10.0
    } else {
        0.0
    }
}

/// Maps an IO error into the crate error type with the affected path.
pub fn io_error(path: &Path, err: std::io::Error) -> Error {
    Error::Assets(format!("{}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_is_plausible() {
        let now = unix_now();
        assert!(now > 1_600_000_000, "{now}");
        assert!(unix_now_millis() / 1000 >= now - 1);
    }

    #[test]
    fn json_accessors_are_type_tolerant() {
        let value: Value = serde_json::from_str(
            r#"{"name":"  Ana  ","empty":"  ","kills":12,"kd":"1.5","flag":true,"nested":{"a":{"b":7}}}"#,
        )
        .unwrap();
        assert_eq!(json_str(&value, "name").as_deref(), Some("Ana"));
        assert_eq!(json_str(&value, "empty"), None);
        assert_eq!(json_str(&value, "missing"), None);
        assert_eq!(json_i64(&value, "kills"), Some(12));
        assert_eq!(json_f64(&value, "kd"), Some(1.5));
        assert_eq!(json_i64(&value, "kd"), None);
        assert!(json_bool(&value, "flag"));
        assert!(!json_bool(&value, "missing"));
        assert_eq!(
            json_path(&value, &["nested", "a", "b"]).and_then(Value::as_i64),
            Some(7)
        );
        assert!(json_path(&value, &["nested", "zzz"]).is_none());
    }

    #[test]
    fn atomic_write_replaces_contents() {
        let dir = std::env::temp_dir().join(format!("valoradar-util-{}", std::process::id()));
        let path = dir.join("cache.json");
        atomic_write(&path, b"one").unwrap();
        atomic_write(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert!(!dir.join("cache.json.tmp").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn atomic_write_survives_concurrent_writers() {
        let dir = std::env::temp_dir().join(format!("valoradar-race-{}", std::process::id()));
        let path = dir.join("settings.json");
        let handles: Vec<_> = (0..8)
            .map(|index| {
                let path = path.clone();
                std::thread::spawn(move || atomic_write(&path, format!("{index}").as_bytes()))
            })
            .collect();
        for handle in handles {
            assert!(handle.join().expect("writer thread panicked").is_ok());
        }
        assert!(std::fs::read(&path).is_ok());
        assert_eq!(
            std::fs::read_dir(&dir)
                .expect("temp dir")
                .filter_map(std::result::Result::ok)
                .count(),
            1
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn json_file_round_trip_and_corruption_handling() {
        let dir = std::env::temp_dir().join(format!("valoradar-json-{}", std::process::id()));
        let path = dir.join("data.json");
        write_json_file(&path, &vec![1, 2, 3]).unwrap();
        assert_eq!(read_json_file::<Vec<i64>>(&path), Some(vec![1, 2, 3]));
        std::fs::write(&path, b"not json").unwrap();
        assert_eq!(read_json_file::<Vec<i64>>(&path), None);
        assert_eq!(read_json_file::<Vec<i64>>(&dir.join("absent.json")), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn intervals_are_clamped_to_sane_bounds() {
        assert_eq!(clamp_interval_ms(0), 2_000);
        assert_eq!(clamp_interval_ms(3_000), 3_000);
        assert_eq!(clamp_interval_ms(10_000_000), 60_000);
    }

    #[test]
    fn round_one_handles_invalid_floats() {
        assert_eq!(round_one(1.24), 1.2);
        assert_eq!(round_one(f64::NAN), 0.0);
        assert_eq!(round_one(f64::INFINITY), 0.0);
    }
}
