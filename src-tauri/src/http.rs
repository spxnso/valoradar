//! HTTP layer: one pooled client for the local API, one for static assets, and
//! the exact-case wire client for the Riot player-data and game-state APIs.
//!
//! Design notes:
//! * Exactly two `reqwest::Client`s exist for the whole process lifetime, so
//!   keep-alive connections are reused and TLS handshakes are not repeated.
//! * The local API is served over a self-signed certificate: TLS verification is
//!   disabled for that client only, and loopback traffic never uses a proxy.
//! * The remote Riot APIs need header names in Riot's exact casing, which
//!   `reqwest` cannot express, so they go through [`crate::wire::Wire`] with a
//!   pre-serialized header block and a pooled keep-alive connection.
//! * Every response is decoded into typed structs by the calling module; this
//!   module only enforces status handling and the one-empty-body rule.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION};
use reqwest::Client;
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::endpoints;
use crate::error::{Error, Result, Scope};
use crate::wire::Wire;

/// Timeout for dialing any host.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
/// Timeout for a whole request.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// How long an idle pooled `reqwest` connection may stay open.
const POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(90);

/// Header carrying the entitlements JWT, in Riot's exact casing.
pub const ENTITLEMENTS_HEADER: &str = "X-Riot-Entitlements-JWT";
/// Header carrying the client platform blob.
pub const CLIENT_PLATFORM_HEADER: &str = "X-Riot-ClientPlatform";
/// Header carrying the client version string.
pub const CLIENT_VERSION_HEADER: &str = "X-Riot-ClientVersion";
/// Header identifying the app; Riot's gateway is tolerant about this one.
pub(crate) const USER_AGENT: &str = concat!("Valoradar/", env!("CARGO_PKG_VERSION"));

/// Basic-auth headers for the local API, rebuilt when the lockfile changes.
#[derive(Debug, Clone)]
pub struct LocalAuth {
    headers: HeaderMap,
}

impl LocalAuth {
    /// Builds `Authorization: Basic base64("riot:" + password)`.
    pub fn new(password: &str) -> Result<Self> {
        let raw = format!("riot:{password}");
        let encoded = base64::engine::general_purpose::STANDARD.encode(raw.as_bytes());
        let mut headers = HeaderMap::with_capacity(2);
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Basic {encoded}"))
                .map_err(|_| Error::Shape("/entitlements basic auth"))?,
        );
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        Ok(Self { headers })
    }
}

/// Remote Riot credentials, rebuilt when tokens or the client version change.
///
/// The header block is serialized once, in Riot's exact casing, and reused by
/// every request. Cloning shares the underlying connection pool.
#[derive(Debug, Clone)]
pub struct RiotAuth {
    wire: Arc<Wire>,
}

impl RiotAuth {
    /// Builds the header block every remote call needs.
    ///
    /// Riot matches these names case-sensitively: lowercased, the same request is
    /// answered `400 INVALID_HEADERS`, so the casing below is load-bearing.
    pub fn new(access: &str, entitlements: &str, client_version: &str) -> Result<Self> {
        let mut headers = Vec::with_capacity(256 + access.len() + entitlements.len());
        push_header(&mut headers, "Authorization", &format!("Bearer {access}"));
        push_header(&mut headers, ENTITLEMENTS_HEADER, entitlements);
        push_header(
            &mut headers,
            CLIENT_PLATFORM_HEADER,
            endpoints::CLIENT_PLATFORM,
        );
        push_header(&mut headers, CLIENT_VERSION_HEADER, client_version);
        push_header(&mut headers, "Accept", "application/json");
        push_header(&mut headers, "User-Agent", USER_AGENT);
        Ok(Self {
            wire: Arc::new(Wire::new(headers)?),
        })
    }

    /// The serialized header block, for tests and diagnostics.
    pub fn header_block(&self) -> &[u8] {
        self.wire.header_block()
    }
}

/// Appends one `Name: value\r\n` line to a serialized header block.
pub(crate) fn push_header(out: &mut Vec<u8>, name: &str, value: &str) {
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b": ");
    out.extend_from_slice(value.as_bytes());
    out.extend_from_slice(b"\r\n");
}

/// Pooled clients plus a request counter for the diagnostics panel.
pub struct Http {
    local: Client,
    assets: Client,
    external: Client,
    requests: AtomicU64,
}

/// A JSON reply that keeps the status and the rate-limit headers.
///
/// The external stats API answers `404`/`429`/`401` as *data* — "that player does
/// not exist", "slow down", "your key is wrong" — so the caller needs the status
/// instead of an opaque transport error.
#[derive(Debug, Clone)]
pub struct JsonReply {
    /// HTTP status.
    pub status: u16,
    /// `retry-after` in seconds, when the server sent one.
    pub retry_after: Option<u64>,
    /// `x-ratelimit-remaining`, when the server sent one.
    pub remaining: Option<u64>,
    /// Decoded body; `Value::Null` when the body was not JSON.
    pub body: serde_json::Value,
}

impl Http {
    /// Creates the pooled clients. Fails only if the TLS backend cannot start.
    pub fn new() -> Result<Self> {
        let local = Client::builder()
            // Self-signed certificate on 127.0.0.1; scoped to this client only.
            .danger_accept_invalid_certs(true)
            .http1_only()
            // Never route loopback traffic through a system/VPN proxy.
            .no_proxy()
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(POOL_IDLE_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent(USER_AGENT)
            .build()?;

        let assets = Client::builder()
            .http1_only()
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(POOL_IDLE_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent(USER_AGENT)
            .build()?;

        // Third pool: the optional community stats API. Separate so a slow or
        // rejecting third party can never starve the loopback or Riot pools.
        let external = Client::builder()
            .http1_only()
            .pool_max_idle_per_host(2)
            .pool_idle_timeout(POOL_IDLE_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent(USER_AGENT)
            .build()?;

        Ok(Self {
            local,
            assets,
            external,
            requests: AtomicU64::new(0),
        })
    }

    /// Total number of HTTP requests issued since start (diagnostics).
    pub fn request_count(&self) -> u64 {
        self.requests.load(Ordering::Relaxed)
    }

    /// Records one request issued outside the pooled clients (the RSO wires).
    pub(crate) fn count_request(&self) {
        self.requests.fetch_add(1, Ordering::Relaxed);
    }

    /// `GET` against the local client API.
    pub async fn local_get<T: DeserializeOwned>(
        &self,
        port: u16,
        path: &str,
        auth: &LocalAuth,
    ) -> Result<T> {
        self.requests.fetch_add(1, Ordering::Relaxed);
        let url = format!("{}{path}", endpoints::local_base(port));
        let request = self.local.get(url).headers(auth.headers.clone());
        self.send(request, Scope::Local, path).await
    }

    /// `GET` against the player-data API of the configured region.
    pub async fn pd_get<T: DeserializeOwned>(
        &self,
        region: &str,
        path: &str,
        auth: &RiotAuth,
    ) -> Result<T> {
        self.requests.fetch_add(1, Ordering::Relaxed);
        let host = endpoints::pd_host(region);
        auth.wire.get(Scope::Pd, &host, path).await
    }

    /// `GET` against the game-state API of the configured region.
    pub async fn glz_get<T: DeserializeOwned>(
        &self,
        region: &str,
        path: &str,
        auth: &RiotAuth,
    ) -> Result<T> {
        self.requests.fetch_add(1, Ordering::Relaxed);
        let host = endpoints::glz_host(region);
        auth.wire.get(Scope::Glz, &host, path).await
    }

    /// `POST` (read-only lookup) against the player-data API.
    pub async fn pd_post<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        region: &str,
        path: &str,
        auth: &RiotAuth,
        body: &B,
    ) -> Result<T> {
        self.requests.fetch_add(1, Ordering::Relaxed);
        let host = endpoints::pd_host(region);
        auth.wire.post(Scope::Pd, &host, path, body).await
    }

    /// `GET` against valorant-api.com (no auth, no key).
    pub async fn assets_get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.requests.fetch_add(1, Ordering::Relaxed);
        let url = format!("{}{path}", endpoints::ASSETS_BASE);
        self.send(self.assets.get(url), Scope::Assets, path).await
    }

    /// `GET` against an external JSON API, keeping the status and the
    /// rate-limit headers. `headers` are sent verbatim.
    pub async fn external_get(
        &self,
        base: &str,
        path: &str,
        headers: &[(&str, String)],
    ) -> Result<JsonReply> {
        self.requests.fetch_add(1, Ordering::Relaxed);
        let mut request = self.external.get(format!("{base}{path}")).header(
            ACCEPT,
            HeaderValue::from_str("application/json").map_err(|_| Error::Shape("accept"))?,
        );
        for (name, value) in headers {
            request = request.header(*name, value.as_str());
        }
        let response = request.send().await?;
        let status = response.status().as_u16();
        let header = |name: &str| -> Option<u64> {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse::<u64>().ok())
        };
        let retry_after = header("retry-after");
        let remaining = header("x-ratelimit-remaining");
        let bytes = response.bytes().await?;
        let body = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        Ok(JsonReply {
            status,
            retry_after,
            remaining,
            body,
        })
    }

    async fn send<T: DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
        scope: Scope,
        path: &str,
    ) -> Result<T> {
        let response = request.send().await?;
        let status = response.status();
        if !status.is_success() {
            // Drop the body without buffering it: error payloads are not needed.
            return Err(Error::status(scope, status.as_u16(), path));
        }
        let bytes = response.bytes().await?;
        if bytes.is_empty() {
            return Err(Error::Shape(path_label(path)));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
}

/// Paths are dynamic strings; leaking is not acceptable, so collapse to a
/// static label. Keeps `Error::Shape` allocation-free and cheap.
pub fn path_label(path: &str) -> &'static str {
    if path.contains("/pregame/") {
        "/pregame"
    } else if path.contains("/core-game/") {
        "/core-game"
    } else if path.contains("/mmr/") {
        "/mmr"
    } else if path.contains("/match-history/") {
        "/match-history"
    } else if path.contains("/match-details/") {
        "/match-details"
    } else if path.contains("/name-service/") {
        "/name-service"
    } else if path.contains("/chat/") {
        "/chat"
    } else if path.contains("/entitlements/") || path.contains("/api/token") {
        "/entitlements"
    } else if path.contains("/riot/account/") {
        "/account"
    } else if matches!(path, "/token" | "/userinfo" | "/authorize") {
        "/rso"
    } else {
        "empty response"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::STANDARD;

    #[test]
    fn local_auth_encodes_riot_prefix() {
        let auth = LocalAuth::new("pw123").unwrap();
        let value = auth
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        let encoded = value.trim_start_matches("Basic ");
        let decoded = STANDARD.decode(encoded).unwrap();
        assert_eq!(String::from_utf8_lossy(&decoded), "riot:pw123");
    }

    #[test]
    fn riot_auth_sends_headers_in_riots_exact_casing() {
        let auth = RiotAuth::new("access", "entitlements", "release-09.00-shipping-1-1").unwrap();
        let block = String::from_utf8(auth.header_block().to_vec()).unwrap();
        // The gateway answers 400 INVALID_HEADERS when these names arrive
        // lowercased, which is what every general-purpose client does by default.
        assert!(
            block.starts_with("Authorization: Bearer access\r\n"),
            "{block}"
        );
        assert!(
            block.contains("X-Riot-Entitlements-JWT: entitlements\r\n"),
            "{block}"
        );
        assert!(
            block.contains(&format!(
                "X-Riot-ClientPlatform: {}\r\n",
                endpoints::CLIENT_PLATFORM
            )),
            "{block}"
        );
        assert!(
            block.contains("X-Riot-ClientVersion: release-09.00-shipping-1-1\r\n"),
            "{block}"
        );
        assert!(block.contains("Accept: application/json\r\n"), "{block}");
        assert!(
            !block.contains("x-riot"),
            "names must not be lowercased: {block}"
        );
    }

    #[test]
    fn path_labels_are_static_and_cover_every_scope() {
        assert_eq!(path_label("/pregame/v1/players/x"), "/pregame");
        assert_eq!(path_label("/core-game/v1/matches/m"), "/core-game");
        assert_eq!(path_label("/mmr/v1/players/x"), "/mmr");
        assert_eq!(path_label("/match-history/v1/history/x"), "/match-history");
        assert_eq!(path_label("/match-details/v1/matches/m"), "/match-details");
        assert_eq!(path_label("/name-service/v2/players"), "/name-service");
        assert_eq!(path_label("/chat/v1/session"), "/chat");
        assert_eq!(path_label("/entitlements/v1/token"), "/entitlements");
        assert_eq!(path_label("/api/token/v1"), "/entitlements");
        assert_eq!(path_label("/token"), "/rso");
        assert_eq!(path_label("/riot/account/v1/accounts/me"), "/account");
        assert_eq!(path_label("/v1/agents"), "empty response");
    }
}
