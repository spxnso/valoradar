//! HTTP layer: two pooled clients (local client API + remote Riot APIs) and
//! precomputed header maps.
//!
//! Design notes:
//! * Exactly two `reqwest::Client`s exist for the whole process lifetime, so
//!   keep-alive connections are reused and TLS handshakes are not repeated.
//! * Auth headers are built once per token refresh into a `HeaderMap`; request
//!   hot paths only clone that small map.
//! * TLS verification is disabled for the local client only (`127.0.0.1`
//!   presents a self-signed certificate). Remote clients keep full validation.
//! * Every response is decoded into `serde_json::Value`-free typed structs by
//!   the calling module; this module only enforces status handling.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use base64::Engine as _;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION};
use reqwest::Client;
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::endpoints;
use crate::error::{Error, Result, Scope};

/// Header carrying the entitlements JWT.
pub const ENTITLEMENTS_HEADER: &str = "x-riot-entitlements-jwt";
/// Header carrying the client platform blob.
pub const CLIENT_PLATFORM_HEADER: &str = "x-riot-client-platform";
/// Header carrying the client version string.
pub const CLIENT_VERSION_HEADER: &str = "x-riot-client-version";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(90);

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

/// Remote Riot headers, rebuilt when tokens or the client version change.
#[derive(Debug, Clone)]
pub struct RiotAuth {
    headers: HeaderMap,
}

impl RiotAuth {
    /// Builds the four headers every remote call needs.
    pub fn new(access: &str, entitlements: &str, client_version: &str) -> Result<Self> {
        let platform = HeaderValue::from_static(endpoints::CLIENT_PLATFORM);
        let version = HeaderValue::from_str(client_version)
            .map_err(|_| Error::Shape("/v1/version client version"))?;
        let access_value = HeaderValue::from_str(&format!("Bearer {access}"))
            .map_err(|_| Error::Shape("/entitlements access token"))?;
        let entitlements_value = HeaderValue::from_str(entitlements)
            .map_err(|_| Error::Shape("/entitlements entitlements token"))?;

        let mut headers = HeaderMap::with_capacity(5);
        headers.insert(AUTHORIZATION, access_value);
        headers.insert(
            HeaderName::from_static(ENTITLEMENTS_HEADER),
            entitlements_value,
        );
        headers.insert(HeaderName::from_static(CLIENT_PLATFORM_HEADER), platform);
        headers.insert(HeaderName::from_static(CLIENT_VERSION_HEADER), version);
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        Ok(Self { headers })
    }
}

/// Pooled HTTP clients plus a request counter for the diagnostics panel.
pub struct Http {
    local: Client,
    remote: Client,
    requests: AtomicU64,
}

impl Http {
    /// Creates both clients. Fails only if the TLS backend cannot start.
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
            .user_agent(concat!("Valoradar/", env!("CARGO_PKG_VERSION")))
            .build()?;

        let remote = Client::builder()
            .http1_only()
            .pool_max_idle_per_host(8)
            .pool_idle_timeout(POOL_IDLE_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent(concat!("Valoradar/", env!("CARGO_PKG_VERSION")))
            .build()?;

        Ok(Self {
            local,
            remote,
            requests: AtomicU64::new(0),
        })
    }

    /// Total number of HTTP requests issued since start (diagnostics).
    pub fn request_count(&self) -> u64 {
        self.requests.load(Ordering::Relaxed)
    }

    /// `GET` against the local client API.
    pub async fn local_get<T: DeserializeOwned>(
        &self,
        port: u16,
        path: &str,
        auth: &LocalAuth,
    ) -> Result<T> {
        let url = format!("{}{path}", endpoints::local_base(port));
        self.send(self.local.get(url), Scope::Local, path, Some(&auth.headers))
            .await
    }

    /// `GET` against the player-data API of the configured region.
    pub async fn pd_get<T: DeserializeOwned>(
        &self,
        region: &str,
        path: &str,
        auth: &RiotAuth,
    ) -> Result<T> {
        let url = format!("{}{path}", endpoints::pd_base(region));
        self.send(self.remote.get(url), Scope::Pd, path, Some(&auth.headers))
            .await
    }

    /// `GET` against the game-state API of the configured region.
    pub async fn glz_get<T: DeserializeOwned>(
        &self,
        region: &str,
        path: &str,
        auth: &RiotAuth,
    ) -> Result<T> {
        let url = format!("{}{path}", endpoints::glz_base(region));
        self.send(self.remote.get(url), Scope::Glz, path, Some(&auth.headers))
            .await
    }

    /// `POST` (read-only lookup) against the player-data API.
    pub async fn pd_post<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        region: &str,
        path: &str,
        auth: &RiotAuth,
        body: &B,
    ) -> Result<T> {
        let url = format!("{}{path}", endpoints::pd_base(region));
        let request = self.remote.post(url).json(body);
        self.send(request, Scope::Pd, path, Some(&auth.headers))
            .await
    }

    /// `GET` against valorant-api.com (no auth, no key).
    pub async fn assets_get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{path}", endpoints::ASSETS_BASE);
        self.send(self.remote.get(url), Scope::Assets, path, None)
            .await
    }

    async fn send<T: DeserializeOwned>(
        &self,
        mut request: reqwest::RequestBuilder,
        scope: Scope,
        path: &str,
        headers: Option<&HeaderMap>,
    ) -> Result<T> {
        if let Some(headers) = headers {
            request = request.headers(headers.clone());
        }
        self.requests.fetch_add(1, Ordering::Relaxed);
        let response = request.send().await?;
        let status = response.status();
        if !status.is_success() {
            // Drop the body without buffering it: error payloads are not needed.
            return Err(Error::status(scope, status.as_u16(), path));
        }
        let bytes = response.bytes().await?;
        if bytes.is_empty() {
            return Err(Error::Shape(path_static(path)));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
}

/// Paths are dynamic strings; leaking is not acceptable, so collapse to a
/// static label. Keeps `Error::Shape` allocation-free and cheap.
fn path_static(path: &str) -> &'static str {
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
    fn riot_auth_sets_all_required_headers() {
        let auth = RiotAuth::new("access", "entitlements", "release-09.00-shipping-1-1").unwrap();
        assert_eq!(
            auth.headers
                .get(AUTHORIZATION)
                .and_then(|v| v.to_str().ok()),
            Some("Bearer access")
        );
        assert_eq!(
            auth.headers
                .get(ENTITLEMENTS_HEADER)
                .and_then(|v| v.to_str().ok()),
            Some("entitlements")
        );
        assert!(auth.headers.contains_key(CLIENT_PLATFORM_HEADER));
        assert_eq!(
            auth.headers
                .get(CLIENT_VERSION_HEADER)
                .and_then(|v| v.to_str().ok()),
            Some("release-09.00-shipping-1-1")
        );
    }

    #[test]
    fn riot_auth_rejects_invalid_header_values() {
        // A newline in the token would be a header injection attempt.
        assert!(RiotAuth::new("bad\ntoken", "e", "v").is_err());
    }

    #[test]
    fn clients_build_and_counter_starts_at_zero() {
        let http = Http::new().unwrap();
        assert_eq!(http.request_count(), 0);
    }

    #[test]
    fn path_static_maps_known_prefixes() {
        assert_eq!(path_static("/pregame/v1/players/x"), "/pregame");
        assert_eq!(path_static("/mmr/v1/players/x"), "/mmr");
        assert_eq!(path_static("/other"), "empty response");
    }
}
