//! Lockfile reading and parsing.
//!
//! The Valorant client writes `%ProgramData%\Riot Games\Metadata\valorant.lockfile`
//! on startup and deletes it on exit. The port inside changes on every restart,
//! so the file is re-read on each poll cycle (a ~80 byte file read, no network).
//!
//! Upstream lockfiles are colon delimited (`name:port:password:protocol:pid`),
//! while some builds/forks write a JSON object. Both are accepted.

use std::path::Path;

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
        let parts: Vec<&str> = raw.split(':').collect();
        // Upstream: name:port:password:protocol:pid
        // Some tools write the bare trio: port:password:pid
        let (port_part, password, pid_part) = match parts.as_slice() {
            [_, port, password, _, pid] => (*port, *password, Some(*pid)),
            [port, password, pid] => (*port, *password, Some(*pid)),
            [_, port, password, _] => (*port, *password, None),
            _ => {
                return Err(Error::LockfileMalformed {
                    reason: format!(
                        "expected 3 to 5 colon separated fields, got {}",
                        parts.len()
                    ),
                });
            }
        };
        let pid = pid_part
            .and_then(|p| p.trim().parse::<u32>().ok())
            .unwrap_or(0);
        let port = port_part
            .trim()
            .parse::<u32>()
            .map_err(|_| Error::LockfileMalformed {
                reason: format!("`{port_part}` is not a port"),
            })?;
        Self::from_parts(port, password.trim(), pid)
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

fn scalar_to_u32(value: &Value) -> Option<u32> {
    value
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<u32>().ok()))
}

/// Reads and parses the real lockfile.
pub async fn read() -> Result<Lockfile> {
    let path = endpoints::lockfile_path();
    read_from(&path).await
}

/// Reads and parses a lockfile at an explicit path (used by tests and mock mode).
pub async fn read_from(path: &Path) -> Result<Lockfile> {
    let raw = tokio::fs::read_to_string(path).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            Error::LockfileMissing {
                path: path.to_string_lossy().into_owned(),
            }
        } else {
            Error::Io(err)
        }
    })?;
    Lockfile::parse(&raw)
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
}
