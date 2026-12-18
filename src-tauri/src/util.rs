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

/// Percent-encodes one form/query component (WHATWG form-urlencoding: space
/// becomes `+`, everything outside the unreserved set becomes `%XX`).
pub fn form_component(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(char::from(HEX[usize::from(byte >> 4)]));
                out.push(char::from(HEX[usize::from(byte & 0x0F)]));
            }
        }
    }
    out
}

/// Serialises key/value pairs as a form body (`a=1&b=2`).
pub fn form_encode(pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (index, (key, value)) in pairs.iter().enumerate() {
        if index > 0 {
            out.push('&');
        }
        out.push_str(&form_component(key));
        out.push('=');
        out.push_str(&form_component(value));
    }
    out
}

/// Decodes one percent-encoded form/query component; `None` when malformed.
pub fn form_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' => {
                let hex = bytes.get(index + 1..index + 3)?;
                let text = std::str::from_utf8(hex).ok()?;
                out.push(u8::from_str_radix(text, 16).ok()?);
                index += 3;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Reads one decoded query parameter from a URL; `None` when absent or malformed.
pub fn query_param(url: &str, key: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    let query = query.split('#').next().unwrap_or(query);
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if form_decode(name).as_deref() == Some(key) {
            return form_decode(value);
        }
    }
    None
}

/// Decodes the payload segment of a JWT **without** verifying its signature.
///
/// Only used for tokens received directly over TLS from Riot (the RSO id
/// token); verifying against Riot's JWKS would add nothing inside that trust
/// boundary, and every parser here must stay allocation-light and panick-free.
pub fn jwt_payload(jwt: &str) -> Option<Value> {
    use base64::Engine as _;
    let payload = jwt.split('.').nth(1)?;
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(payload))
        .ok()?;
    serde_json::from_slice(&decoded).ok()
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

    #[test]
    fn form_encoding_round_trips() {
        assert_eq!(form_component("a b+c/d:e"), "a+b%2Bc%2Fd%3Ae");
        assert_eq!(
            form_encode(&[
                ("grant_type", "authorization_code"),
                ("redirect_uri", "valoradar://rso-callback"),
            ]),
            "grant_type=authorization_code&redirect_uri=valoradar%3A%2F%2Frso-callback"
        );
        assert_eq!(
            form_decode("valoradar%3A%2F%2Frso-callback").as_deref(),
            Some("valoradar://rso-callback")
        );
        assert_eq!(form_decode("a+b").as_deref(), Some("a b"));
        assert_eq!(form_decode("%zz"), None);
        assert_eq!(form_decode("%4"), None);
        assert_eq!(form_encode(&[]), "");
    }

    #[test]
    fn query_params_are_read_and_decoded() {
        let url = "valoradar://rso-callback?code=abc%20123&state=xyz#frag";
        assert_eq!(query_param(url, "code").as_deref(), Some("abc 123"));
        assert_eq!(query_param(url, "state").as_deref(), Some("xyz"));
        assert_eq!(query_param(url, "missing"), None);
        assert_eq!(query_param("valoradar://rso-callback", "code"), None);
        assert_eq!(query_param("?code=", "code").as_deref(), Some(""));
    }

    #[test]
    fn jwt_payload_decodes_the_middle_segment() {
        use base64::Engine as _;
        let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let jwt = format!("h.{}.s", engine.encode(br#"{"sub":"puuid-1"}"#));
        let sub = jwt_payload(&jwt)
            .and_then(|value| value.get("sub").and_then(Value::as_str).map(str::to_string));
        assert_eq!(sub.as_deref(), Some("puuid-1"));
        assert_eq!(jwt_payload("not-a-jwt"), None);
        assert_eq!(jwt_payload("a.b"), None);
        assert_eq!(jwt_payload("a.!!!.s"), None);
    }
}
