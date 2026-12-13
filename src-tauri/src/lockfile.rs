//! Lockfile reading and parsing.
//!
//! The client publishes its local API in a lockfile on startup and deletes it on
//! exit. Older builds wrote `%ProgramData%\Riot Games\Metadata\valorant.lockfile`;
//! current ones serve the API from the Riot Client process and write
//! `%LOCALAPPDATA%\Riot Games\Riot Client\Config\lockfile`, so every known
//! location is scanned (see [`endpoints::lockfile_paths`]). The port inside
//! changes on every restart, so the file is re-read on each poll cycle (a ~80
//! byte file read, no network).
//!
//! Upstream lockfiles are colon delimited (`name:port:password:protocol:pid`),
//! while some builds/forks write a JSON object. Both are accepted.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::endpoints;
use crate::error::{Error, Result};

/// Parsed lockfile contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lockfile {
    /// HTTPS port of the local API.
    pub port: u16,
    /// Basic-auth password.
    pub password: String,
    /// PID of the owning client process.
    pub pid: u32,
}

impl Lockfile {
    /// Parses raw lockfile text in either supported format.
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(Error::LockfileMalformed {
                reason: "file is empty".to_string(),
            });
        }
        if trimmed.starts_with('{') {
            return Self::parse_json(trimmed);
        }
        Self::parse_colon(trimmed)
    }

    fn parse_json(raw: &str) -> Result<Self> {
        let value: Value = serde_json::from_str(raw)?;
        // `port`/`pid` may be numbers or numeric strings depending on producer.
        let port =
            value
                .get("port")
                .and_then(scalar_to_u32)
                .ok_or_else(|| Error::LockfileMalformed {
                    reason: "missing numeric `port`".to_string(),
                })?;
        let password = value
            .get("password")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::LockfileMalformed {
                reason: "missing `password`".to_string(),
            })?;
        let pid = value.get("pid").and_then(scalar_to_u32).unwrap_or(0);

        Self::from_parts(port, password, pid)
    }

    fn parse_colon(raw: &str) -> Result<Self> {
        let parts: Vec<&str> = raw.split(':').map(str::trim).collect();
        // Two live field orders, told apart by where the protocol sits:
        //   game client:  name:port:password:protocol:pid
        //   Riot Client:  name:pid:port:password:protocol
        // Reading the wrong order yields a plausible-looking port that refuses
        // connections, so the protocol token decides instead of the field count.
        match parts.iter().position(|part| is_protocol(part)) {
            Some(3) => {
                let port = parse_port(parts[1])?;
                let pid = parts.get(4).and_then(|part| part.parse::<u32>().ok());
                Self::from_parts(port, parts[2], pid.unwrap_or(0))
            }
            Some(4) => {
                let port = parse_port(parts[2])?;
                let pid = parts[1].parse::<u32>().ok().unwrap_or(0);
                Self::from_parts(port, parts[3], pid)
            }
            _ => Self::parse_without_protocol(&parts),
        }
    }

    /// Bare `port:password:pid`, or a protocol-less `name:port:password[:pid]`.
    fn parse_without_protocol(parts: &[&str]) -> Result<Self> {
        let (port_part, password, pid_part) = match parts {
            [_, port, password, _] => (*port, *password, None),
            [port, password, pid] => (*port, *password, Some(*pid)),
            [port, password] => (*port, *password, None),
            _ => {
                return Err(Error::LockfileMalformed {
                    reason: format!(
                        "expected 2 to 5 colon separated fields, got {}",
                        parts.len()
                    ),
                });
            }
        };
        let pid = pid_part.and_then(|part| part.parse::<u32>().ok());
        let port = parse_port(port_part)?;
        Self::from_parts(port, password, pid.unwrap_or(0))
    }

    fn from_parts(port: u32, password: &str, pid: u32) -> Result<Self> {
        if password.is_empty() {
            return Err(Error::LockfileMalformed {
                reason: "empty password".to_string(),
            });
        }
        let port = u16::try_from(port).map_err(|_| Error::LockfileMalformed {
            reason: format!("port {port} out of range"),
        })?;
        if port == 0 {
            return Err(Error::LockfileMalformed {
                reason: "port 0".to_string(),
            });
        }
        Ok(Self {
            port,
            password: password.to_string(),
            pid,
        })
    }

    /// True when a newer file describes the same client instance.
    pub fn same_client(&self, other: &Self) -> bool {
        self.port == other.port && self.password == other.password
    }
}

/// `https`/`http` mark the protocol field, wherever the producer put it.
fn is_protocol(part: &str) -> bool {
    part.eq_ignore_ascii_case("https") || part.eq_ignore_ascii_case("http")
}

fn parse_port(part: &str) -> Result<u32> {
    part.parse::<u32>().map_err(|_| Error::LockfileMalformed {
        reason: format!("`{part}` is not a port"),
    })
}

fn scalar_to_u32(value: &Value) -> Option<u32> {
    value
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<u32>().ok()))
}

/// Reads and parses the first usable lockfile out of [`endpoints::lockfile_paths`].
pub async fn read() -> Result<Lockfile> {
    read_first(&endpoints::lockfile_paths()).await
}

/// Scans candidate paths in order and returns the first lockfile that parses.
///
/// Zero-byte files are skipped: the patcher leaves placeholders with that name
/// next to the real one. When nothing parses, the error kept for the caller is
/// the most specific one observed, so the UI can tell a stopped client from a
/// corrupt file.
pub async fn read_first(paths: &[PathBuf]) -> Result<Lockfile> {
    let mut malformed = None;
    for path in paths {
        let Some(raw) = read_text(path).await? else {
            continue;
        };
        if raw.trim().is_empty() {
            continue;
        }
        match Lockfile::parse(&raw) {
            Ok(lockfile) => return Ok(lockfile),
            Err(err) => {
                malformed.get_or_insert(err);
            }
        }
    }
    match malformed {
        Some(err) => Err(err),
        None => Err(Error::LockfileMissing {
            path: paths
                .first()
                .map_or_else(String::new, |path| path.to_string_lossy().into_owned()),
        }),
    }
}

/// Reads and parses a lockfile at an explicit path (used by tests and mock mode).
pub async fn read_from(path: &Path) -> Result<Lockfile> {
    let Some(raw) = read_text(path).await? else {
        return Err(Error::LockfileMissing {
            path: path.to_string_lossy().into_owned(),
        });
    };
    Lockfile::parse(&raw)
}

/// Whole file as text, or `None` when it does not exist (the client is closed).
async fn read_text(path: &Path) -> Result<Option<String>> {
    match tokio::fs::read_to_string(path).await {
        Ok(raw) => Ok(Some(raw)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(Error::Io(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_upstream_colon_format() {
        let lf = Lockfile::parse("VALORANT:52123:8jrCk2hBq9LmQ:https:9124\n").unwrap();
        assert_eq!(lf.port, 52123);
        assert_eq!(lf.password, "8jrCk2hBq9LmQ");
        assert_eq!(lf.pid, 9124);
    }

    #[test]
    fn parses_bare_trio() {
        let lf = Lockfile::parse("52123:secret:9124").unwrap();
        assert_eq!((lf.port, lf.pid), (52123, 9124));
        assert_eq!(lf.password, "secret");
    }

    #[test]
    fn parses_riot_client_format() {
        // `name:pid:port:password:protocol` — the port is the third field, not
        // the second; reading it the other way round dials the PID.
        let lf = Lockfile::parse("Riot Client:6692:58969:WhkmPjGXaTHwzUjDMH6sgg:https\n").unwrap();
        assert_eq!(lf.port, 58969);
        assert_eq!(lf.password, "WhkmPjGXaTHwzUjDMH6sgg");
        assert_eq!(lf.pid, 6692);
    }

    #[test]
    fn parses_json_format() {
        let lf = Lockfile::parse(r#"{"port": 52123, "password": "abc", "pid": 42}"#).unwrap();
        assert_eq!(lf.port, 52123);
        assert_eq!(lf.password, "abc");
        assert_eq!(lf.pid, 42);
    }

    #[test]
    fn parses_json_with_string_numbers() {
        let lf = Lockfile::parse(r#"{"port":"52123","password":"abc","pid":"42"}"#).unwrap();
        assert_eq!(lf.port, 52123);
        assert_eq!(lf.pid, 42);
    }

    #[test]
    fn rejects_garbage_without_panicking() {
        for raw in [
            "",
            "   ",
            "VALORANT",
            "VALORANT:not-a-port:pw:https:1",
            "{}",
            r#"{"port":70000,"password":"x"}"#,
            r#"{"port":1234}"#,
            r#"{"port":1234,"password":""}"#,
            "0:pw:1",
        ] {
            assert!(Lockfile::parse(raw).is_err(), "should reject {raw:?}");
        }
    }

    #[test]
    fn same_client_compares_port_and_password() {
        let a = Lockfile::parse("VALORANT:1:pw:https:1").unwrap();
        let b = Lockfile::parse("VALORANT:1:pw:https:2").unwrap();
        let c = Lockfile::parse("VALORANT:2:pw:https:1").unwrap();
        assert!(a.same_client(&b));
        assert!(!a.same_client(&c));
    }

    #[tokio::test]
    async fn read_from_reports_missing_file() {
        let missing = std::env::temp_dir().join("valoradar-no-such-lockfile");
        let err = read_from(&missing).await.err();
        assert!(matches!(err, Some(Error::LockfileMissing { .. })));
    }

    #[tokio::test]
    async fn read_from_parses_a_real_file() {
        let dir = std::env::temp_dir().join(format!("valoradar-lf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("valorant.lockfile");
        std::fs::write(&path, "VALORANT:12345:pw:https:7").unwrap();
        let lf = read_from(&path).await.unwrap();
        assert_eq!(lf.port, 12345);
        assert_eq!(lf.pid, 7);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Scratch directory with a unique name per test.
    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("valoradar-lf-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn read_first_skips_zero_byte_placeholders() {
        let dir = scratch("placeholder");
        let placeholder = dir.join("valorant.lockfile");
        let real = dir.join("lockfile");
        std::fs::write(&placeholder, "").unwrap();
        std::fs::write(&real, "Riot Client:58969:pw:https:6692").unwrap();

        let lockfile = read_first(&[placeholder, real]).await.unwrap();
        assert_eq!(lockfile.port, 58969);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn read_first_falls_back_when_the_first_file_is_absent() {
        let dir = scratch("fallback");
        let missing = dir.join("valorant.lockfile");
        let real = dir.join("lockfile");
        std::fs::write(&real, "Riot Client:58969:pw:https:6692").unwrap();

        assert!(read_first(std::slice::from_ref(&missing)).await.is_err());
        let lockfile = read_first(&[missing, real]).await.unwrap();
        assert_eq!(lockfile.password, "pw");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn read_first_keeps_the_most_specific_error() {
        let dir = scratch("errors");
        let corrupt = dir.join("corrupt.lockfile");
        std::fs::write(&corrupt, "definitely:not:a:lockfile").unwrap();

        let missing_only = read_first(&[dir.join("absent.lockfile")]).await;
        assert!(matches!(missing_only, Err(Error::LockfileMissing { .. })));

        let unreadable = read_first(&[corrupt, dir.join("absent.lockfile")]).await;
        assert!(matches!(unreadable, Err(Error::LockfileMalformed { .. })));

        assert!(matches!(
            read_first(&[]).await,
            Err(Error::LockfileMissing { .. })
        ));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Opt-in check against the client running on this machine.
    ///
    /// `cargo test -- --ignored live_` exercises the real discovery plus the two
    /// local credential requests; it is skipped in a normal run because it needs
    /// a signed-in client.
    #[tokio::test]
    #[ignore = "needs a running, signed-in Valorant client"]
    async fn live_lockfile_signs_in() {
        let lockfile = read().await.unwrap();
        let http = crate::http::Http::new().unwrap();
        let local = crate::http::LocalAuth::new(&lockfile.password).unwrap();
        let (session, tokens) =
            crate::auth::refresh(&http, lockfile.port, &local, crate::util::unix_now())
                .await
                .unwrap();
        assert!(!session.puuid.is_empty());
        assert!(!tokens.access.is_empty());
        assert!(!tokens.entitlements.is_empty());
    }

    /// Opt-in check that the remote half of the sign-in works end to end.
    ///
    /// `cargo test -- --ignored live_` fetches the live client version, builds
    /// the remote headers and reads the signed-in account's rank.
    #[tokio::test]
    #[ignore = "needs a running, signed-in Valorant client and network access"]
    async fn live_rank_lookup_succeeds() {
        let lockfile = read().await.unwrap();
        let http = crate::http::Http::new().unwrap();
        let local = crate::http::LocalAuth::new(&lockfile.password).unwrap();
        let (session, tokens) =
            crate::auth::refresh(&http, lockfile.port, &local, crate::util::unix_now())
                .await
                .unwrap();
        let version: serde_json::Value = http
            .assets_get(crate::endpoints::path::VERSION)
            .await
            .unwrap();
        let client_version =
            crate::assets::parse_version(&version).expect("version payload carries a build id");
        eprintln!(
            "DEBUG version={client_version:?} platform_len={} platform_tail={:?}",
            crate::endpoints::CLIENT_PLATFORM.len(),
            &crate::endpoints::CLIENT_PLATFORM[120..140]
        );
        let remote =
            crate::http::RiotAuth::new(&tokens.access, &tokens.entitlements, &client_version)
                .unwrap();
        let mmr: serde_json::Value = http
            .pd_get(
                "eu",
                &crate::endpoints::path::mmr_player(&session.puuid),
                &remote,
            )
            .await
            .unwrap();
        // Any signed-in account answers with a tier ladder, ranked or not.
        assert!(
            mmr.get("QueueSkills").is_some() || mmr.get("LatestCompetitiveUpdate").is_some(),
            "{mmr}"
        );
    }
}
