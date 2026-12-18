//! Local-API session and token handling.
//!
//! Two credentials come from the local client:
//! * `/chat/v1/session` -> own PUUID + Riot ID,
//! * `/entitlements/v1/token` -> access token (Bearer) and entitlements JWT
//!   (`X-Riot-Entitlements-JWT`).
//!
//! Tokens are cached and only refreshed when they are close to expiry, when the
//! lockfile changes (client restart) or after a 401 from a remote endpoint.

use serde::Serialize;
use serde_json::Value;

use crate::endpoints;
use crate::error::{Error, Result};
use crate::http::{Http, LocalAuth};
use crate::util::unix_now;

/// Refresh this many seconds before the advertised TTL elapses.
pub(crate) const TOKEN_SAFETY_MARGIN: i64 = 60;
/// Assumed TTL when the client does not report one.
const DEFAULT_TOKEN_TTL: i64 = 300;

/// Own identity from `/chat/v1/session`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// Own PUUID.
    pub puuid: String,
    /// Name part of the Riot ID.
    pub game_name: String,
    /// Tag part of the Riot ID (e.g. `EUW`).
    pub tag_line: String,
}

impl Session {
    /// Parses the session payload.
    pub fn parse(value: &Value) -> Result<Self> {
        let puuid =
            str_field(value, "puuid")
                .filter(|s| !s.is_empty())
                .ok_or(Error::MissingField {
                    field: "puuid",
                    origin: "/chat/v1/session",
                })?;
        Ok(Self {
            puuid,
            game_name: str_field(value, "game_name").unwrap_or_default(),
            tag_line: str_field(value, "game_tag").unwrap_or_default(),
        })
    }

    /// `Name#TAG`, or the PUUID when the display name is hidden.
    pub fn riot_id(&self) -> String {
        if self.game_name.is_empty() {
            self.puuid.clone()
        } else if self.tag_line.is_empty() {
            self.game_name.clone()
        } else {
            format!("{}#{}", self.game_name, self.tag_line)
        }
    }
}

/// Access + entitlements tokens with their expiry.
#[derive(Debug, Clone, Default)]
pub struct Tokens {
    /// Bearer token.
    pub access: String,
    /// `X-Riot-Entitlements-JWT` value.
    pub entitlements: String,
    /// Unix seconds after which the tokens must be refreshed.
    pub expires_at: i64,
}

impl Tokens {
    /// True when the tokens are still usable at `now`.
    pub fn is_fresh(&self, now: i64) -> bool {
        !self.access.is_empty() && !self.entitlements.is_empty() && self.expires_at > now
    }
}

/// Cached credentials plus the identity of the source they belong to.
///
/// The source key is `port:password` for the local client (a client restart
/// changes it) and `rso:{puuid}` for Riot Sign-On (an account switch changes
/// it), so one store serves both auth sources without ever mixing tokens.
#[derive(Debug, Default)]
pub struct AuthState {
    session: Option<Session>,
    tokens: Tokens,
    source_key: String,
}

impl AuthState {
    /// True when a session and fresh tokens exist for this source key.
    pub fn is_ready(&self, key: &str, now: i64) -> bool {
        self.session.is_some() && self.source_key == key && self.tokens.is_fresh(now)
    }

    /// Own session, if fetched.
    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    /// Current tokens (may be stale; check [`AuthState::is_ready`]).
    pub fn tokens(&self) -> &Tokens {
        &self.tokens
    }

    /// Drops the cached tokens but keeps the session (used after a 401).
    pub fn expire_tokens(&mut self) {
        self.tokens = Tokens::default();
    }

    /// Forgets everything; called when the credential source disappears or changes.
    pub fn reset(&mut self) {
        self.session = None;
        self.tokens = Tokens::default();
        self.source_key.clear();
    }

    /// Stores freshly fetched credentials under their source key.
    pub fn apply(&mut self, key: &str, session: Session, tokens: Tokens) {
        self.source_key = key.to_string();
        self.session = Some(session);
        self.tokens = tokens;
    }
}

/// Source key of the local client: the lockfile's port and password.
pub fn lockfile_key(lf: &crate::lockfile::Lockfile) -> String {
    format!("{}:{}", lf.port, lf.password)
}

/// Where the engine's credentials come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthSource {
    /// The local Riot Client lockfile (desktop).
    Lockfile,
    /// Riot Sign-On, the OAuth flow (Android; opt-in on desktop for testing).
    Rso,
}

impl AuthSource {
    /// Label exposed to the frontend through `Meta::auth_method`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Lockfile => "lockfile",
            Self::Rso => "rso",
        }
    }
}

/// Fetches the own session from the local API.
pub async fn fetch_session(http: &Http, port: u16, auth: &LocalAuth) -> Result<Session> {
    let value: Value = http
        .local_get(port, endpoints::path::CHAT_SESSION, auth)
        .await?;
    Session::parse(&value)
}

/// Fetches access + entitlements tokens from the local API.
pub async fn fetch_tokens(http: &Http, port: u16, auth: &LocalAuth, now: i64) -> Result<Tokens> {
    let value: Value = http
        .local_get(port, endpoints::path::ENTITLEMENTS, auth)
        .await?;
    parse_tokens(&value, now)
}

/// Fetches both credentials in sequence (two local requests, no network egress).
pub async fn refresh(
    http: &Http,
    port: u16,
    auth: &LocalAuth,
    now: i64,
) -> Result<(Session, Tokens)> {
    let session = fetch_session(http, port, auth).await?;
    let tokens = fetch_tokens(http, port, auth, now).await?;
    Ok((session, tokens))
}

/// Parses the entitlements payload.
pub fn parse_tokens(value: &Value, now: i64) -> Result<Tokens> {
    let access = str_field(value, "accessToken")
        .filter(|s| !s.is_empty())
        .ok_or(Error::MissingField {
            field: "accessToken",
            origin: "/entitlements/v1/token",
        })?;
    let entitlements = select_entitlements(value).ok_or(Error::MissingField {
        field: "entitlementsToken",
        origin: "/entitlements/v1/token",
    })?;
    let ttl = value
        .get("tokenTTL")
        .and_then(number_field)
        .map(|ttl| ttl as i64)
        .filter(|ttl| *ttl > 0)
        .unwrap_or(DEFAULT_TOKEN_TTL);
    Ok(Tokens {
        access,
        entitlements,
        expires_at: now + ttl - TOKEN_SAFETY_MARGIN,
    })
}

/// Chooses the JWT to send as `X-Riot-Entitlements-JWT`.
///
/// Builds differ: some return a ready `entitlementsToken`, others only an
/// `entitlements` array of per-service JWTs. When scanning the array, prefer the
/// token whose payload mentions `valorant`.
fn select_entitlements(value: &Value) -> Option<String> {
    if let Some(token) = str_field(value, "entitlementsToken").filter(|s| !s.is_empty()) {
        return Some(token);
    }
    if let Some(array) = value.get("entitlements").and_then(Value::as_array) {
        let mut first: Option<String> = None;
        for entry in array {
            let Some(token) = entry.as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            if first.is_none() {
                first = Some(token.to_string());
            }
            if jwt_mentions(token, "valorant") {
                return Some(token.to_string());
            }
        }
        if first.is_some() {
            return first;
        }
    }
    str_field(value, "token").filter(|s| !s.is_empty())
}

/// Checks whether a JWT payload contains `needle` (case-insensitive).
fn jwt_mentions(jwt: &str, needle: &str) -> bool {
    crate::util::jwt_payload(jwt)
        .map(|payload| payload.to_string().to_lowercase().contains(needle))
        .unwrap_or(false)
}

fn str_field(value: &Value, field: &str) -> Option<String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(ToString::to_string)
}

fn number_field(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
}

/// Builds a fake JWT with the given payload for tests and mock mode.
#[cfg(test)]
fn fake_jwt(payload: &str) -> String {
    use base64::Engine as _;
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    format!("h.{}.s", engine.encode(payload.as_bytes()))
}

/// Convenience used by the engine: `now` from the system clock.
pub fn tokens_are_fresh(tokens: &Tokens) -> bool {
    tokens.is_fresh(unix_now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_session_payload() {
        let value: Value = serde_json::from_str(
            r#"{"puuid":"f0e1","game_name":"Player","game_tag":"EUW","state":"chat"}"#,
        )
        .unwrap();
        let session = Session::parse(&value).unwrap();
        assert_eq!(session.puuid, "f0e1");
        assert_eq!(session.riot_id(), "Player#EUW");
    }

    #[test]
    fn session_without_puuid_is_an_error_not_a_panic() {
        let value: Value = serde_json::from_str(r#"{"game_name":"Player"}"#).unwrap();
        assert!(Session::parse(&value).is_err());
    }

    #[test]
    fn riot_id_degrades_when_parts_are_missing() {
        let session = Session {
            puuid: "abc".into(),
            game_name: String::new(),
            tag_line: "EUW".into(),
        };
        assert_eq!(session.riot_id(), "abc");
        let session = Session {
            puuid: "abc".into(),
            game_name: "Name".into(),
            tag_line: String::new(),
        };
        assert_eq!(session.riot_id(), "Name");
    }

    #[test]
    fn parses_tokens_with_explicit_entitlements_token() {
        let value: Value = serde_json::from_str(
            r#"{"accessToken":"AT","tokenTTL":600.0,"entitlementsToken":"ET"}"#,
        )
        .unwrap();
        let tokens = parse_tokens(&value, 1_000).unwrap();
        assert_eq!(tokens.access, "AT");
        assert_eq!(tokens.entitlements, "ET");
        assert_eq!(tokens.expires_at, 1_000 + 600 - TOKEN_SAFETY_MARGIN);
        assert!(tokens.is_fresh(1_000));
        assert!(!tokens.is_fresh(tokens.expires_at));
    }

    #[test]
    fn picks_the_valorant_jwt_from_an_entitlements_array() {
        let other = fake_jwt(r#"{"ent":["chat"]}"#);
        let valorant = fake_jwt(r#"{"ent":["valorant","chat"]}"#);
        let value: Value = serde_json::from_str(&format!(
            r#"{{"accessToken":"AT","tokenTTL":300,"entitlements":["{other}","{valorant}"]}}"#
        ))
        .unwrap();
        let tokens = parse_tokens(&value, 0).unwrap();
        assert_eq!(tokens.entitlements, valorant);
    }

    #[test]
    fn falls_back_to_first_entitlement_when_none_mention_valorant() {
        let first = fake_jwt(r#"{"ent":["chat"]}"#);
        let second = fake_jwt(r#"{"ent":["other"]}"#);
        let value: Value = serde_json::from_str(&format!(
            r#"{{"accessToken":"AT","entitlements":["{first}","{second}"]}}"#
        ))
        .unwrap();
        let tokens = parse_tokens(&value, 0).unwrap();
        assert_eq!(tokens.entitlements, first);
    }

    #[test]
    fn default_ttl_applied_when_missing() {
        let value: Value =
            serde_json::from_str(r#"{"accessToken":"AT","entitlementsToken":"ET"}"#).unwrap();
        let tokens = parse_tokens(&value, 0).unwrap();
        assert_eq!(tokens.expires_at, DEFAULT_TOKEN_TTL - TOKEN_SAFETY_MARGIN);
    }

    #[test]
    fn missing_access_token_is_an_error() {
        let value: Value = serde_json::from_str(r#"{"entitlementsToken":"ET"}"#).unwrap();
        assert!(parse_tokens(&value, 0).is_err());
    }

    #[test]
    fn auth_state_tracks_freshness_and_source_identity() {
        let lf = crate::lockfile::Lockfile {
            port: 1,
            password: "pw".into(),
            pid: 2,
        };
        let key = lockfile_key(&lf);
        let mut state = AuthState::default();
        assert!(!state.is_ready(&key, 100));

        state.apply(
            &key,
            Session {
                puuid: "p".into(),
                ..Session::default()
            },
            Tokens {
                access: "a".into(),
                entitlements: "e".into(),
                expires_at: 200,
            },
        );
        assert!(state.is_ready(&key, 100));
        assert!(!state.is_ready(&key, 201));

        state.expire_tokens();
        assert!(!state.is_ready(&key, 100));
        assert!(state.session().is_some());

        let other = lockfile_key(&crate::lockfile::Lockfile {
            port: 9,
            password: "pw".into(),
            pid: 2,
        });
        assert!(!state.is_ready(&other, 100));
        state.reset();
        assert!(state.session().is_none());
        assert!(!state.is_ready(&key, 100));
    }
}
