//! Riot Sign-On (RSO) auth source for targets without a local game client.
//!
//! Android has no Riot Client, no lockfile and no `127.0.0.1` API, so the two
//! local credentials the desktop engine reads (`/chat/v1/session` and
//! `/entitlements/v1/token`) are replaced by the OAuth authorization-code flow:
//!
//! 1. [`begin_login`] builds the authorize URL; a command opens it in the
//!    system browser.
//! 2. Riot redirects to the registered `redirect_uri` (an app deep link) with
//!    a `code`; [`handle_callback`] exchanges it at `auth.riotgames.com/token`.
//! 3. The access token is exchanged for the entitlements JWT at
//!    `entitlements.auth.riotgames.com`, and the own Riot ID comes from the
//!    official account API (`/riot/account/v1/accounts/me`).
//! 4. [`ensure_fresh`] refreshes the access token with the stored refresh
//!    token once it expires. The resulting credentials are mirrored into
//!    [`crate::auth::AuthState`] under the `rso:{puuid}` source key, so the
//!    engine, profile, store and match modules work completely unchanged.
//!
//! Secrets (client secret, refresh token) live in `rso.json` /
//! `rso-session.json` inside the app data directory and never reach the
//! frontend: the config command is write-only and the meta command reports
//! only whether a config exists. The flow stays inert until a real RSO client
//! is registered with Riot — without `client_id`/`client_secret`/
//! `redirect_uri` every entry point answers [`Error::NotConfigured`].

use std::path::Path;
use std::sync::Arc;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::{Session, Tokens, TOKEN_SAFETY_MARGIN};
use crate::endpoints;
use crate::error::{Error, Result, Scope};
use crate::http::{push_header, Http, USER_AGENT};
use crate::shared::{read, write, Shared};
use crate::util::{jwt_payload, query_param, unix_now};
use crate::wire::Wire;

/// File holding the RSO client configuration (write-only from the UI).
pub const CONFIG_FILE: &str = "rso.json";
/// File holding the persisted sign-in session (refresh token + identity).
pub const SESSION_FILE: &str = "rso-session.json";
/// Default OAuth scopes: identity plus refresh tokens (`offline_access` is
/// what makes Riot issue a refresh token at all).
pub const DEFAULT_SCOPE: &str = "openid offline_access";
/// Assumed access-token TTL when the response omits `expires_in`.
const DEFAULT_EXPIRES_IN: i64 = 600;

/// RSO client registration. Every field must match the Riot Developer Portal
/// application exactly — above all the redirect URI, which Riot compares
/// character for character.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RsoConfig {
    /// Client id issued by Riot.
    pub client_id: String,
    /// Client secret issued by Riot. Stored on disk, never sent to the frontend.
    pub client_secret: String,
    /// Redirect URI registered with Riot; the app deep link on Android.
    pub redirect_uri: String,
    /// Space-separated OAuth scopes; empty means [`DEFAULT_SCOPE`].
    pub scope: String,
}

impl RsoConfig {
    /// True when every required field is filled in.
    pub fn is_configured(&self) -> bool {
        !self.client_id.trim().is_empty()
            && !self.client_secret.trim().is_empty()
            && !self.redirect_uri.trim().is_empty()
    }

    fn scope_or_default(&self) -> &str {
        if self.scope.trim().is_empty() {
            DEFAULT_SCOPE
        } else {
            &self.scope
        }
    }
}

/// Loads the config, returning the empty default when absent or corrupt.
pub fn load_config(data_dir: &Path) -> RsoConfig {
    crate::util::read_json_file(&data_dir.join(CONFIG_FILE)).unwrap_or_default()
}

/// Persists the config atomically.
pub fn save_config(data_dir: &Path, config: &RsoConfig) -> Result<()> {
    crate::util::write_json_file(&data_dir.join(CONFIG_FILE), config)
}

/// The persisted sign-in: everything needed to refresh without a new login.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StoredSession {
    /// Refresh token; rotated by Riot on some refreshes.
    pub refresh_token: String,
    /// Own PUUID.
    pub puuid: String,
    /// Riot ID name part.
    pub game_name: String,
    /// Riot ID tag part.
    pub tag_line: String,
}

/// Live RSO state kept beside `Shared::auth`.
#[derive(Debug, Default)]
pub struct RsoState {
    config: RsoConfig,
    session: Option<StoredSession>,
    tokens: Tokens,
    /// CSRF nonce of the login currently in flight.
    pending_state: Option<String>,
    /// Kind of the last failure, surfaced through the snapshot note.
    last_error: String,
}

impl RsoState {
    /// Loads config and session from the app data directory.
    pub fn load(data_dir: &Path) -> Self {
        Self {
            config: load_config(data_dir),
            session: crate::util::read_json_file(&data_dir.join(SESSION_FILE)),
            ..Self::default()
        }
    }
}

/// Source key under which RSO credentials live in [`crate::auth::AuthState`].
pub fn source_key(puuid: &str) -> String {
    format!("rso:{puuid}")
}

/// Answer of `auth.riotgames.com/token`.
#[derive(Debug, Clone, Default)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
    expires_in: i64,
}

/// Parses the token endpoint answer; only the access token is required.
fn parse_token_response(value: &Value) -> Result<TokenResponse> {
    let access_token = crate::util::json_str(value, "access_token").ok_or(Error::MissingField {
        field: "access_token",
        origin: "/token",
    })?;
    let expires_in = crate::util::json_i64(value, "expires_in")
        .filter(|ttl| *ttl > 0)
        .unwrap_or(DEFAULT_EXPIRES_IN);
    Ok(TokenResponse {
        access_token,
        refresh_token: crate::util::json_str(value, "refresh_token"),
        id_token: crate::util::json_str(value, "id_token"),
        expires_in,
    })
}

/// PUUID (`sub`) carried by the RSO id token.
fn puuid_from_id_token(id_token: &str) -> Option<String> {
    jwt_payload(id_token)
        .and_then(|payload| crate::util::json_str(&payload, "sub"))
        .filter(|sub| !sub.is_empty())
}

/// Parses the entitlements exchange answer.
fn parse_entitlements(value: &Value) -> Result<String> {
    crate::util::json_str(value, "entitlements_token").ok_or(Error::MissingField {
        field: "entitlements_token",
        origin: "/api/token/v1",
    })
}

/// Own identity from the official account API.
fn parse_account(value: &Value) -> Result<Session> {
    let puuid = crate::util::json_str(value, "puuid").ok_or(Error::MissingField {
        field: "puuid",
        origin: "/riot/account/v1/accounts/me",
    })?;
    Ok(Session {
        puuid,
        game_name: crate::util::json_str(value, "gameName").unwrap_or_default(),
        tag_line: crate::util::json_str(value, "tagLine").unwrap_or_default(),
    })
}

/// Wire client authenticating with the client credentials (HTTP Basic).
fn basic_wire(config: &RsoConfig) -> Result<Wire> {
    let raw = format!(
        "{}:{}",
        config.client_id.trim(),
        config.client_secret.trim()
    );
    let encoded = base64::engine::general_purpose::STANDARD.encode(raw.as_bytes());
    let mut headers = Vec::with_capacity(128 + encoded.len());
    push_header(&mut headers, "Authorization", &format!("Basic {encoded}"));
    push_header(&mut headers, "Accept", "application/json");
    push_header(&mut headers, "User-Agent", USER_AGENT);
    Wire::new(headers)
}

/// Wire client authenticating with an RSO access token (Bearer).
fn bearer_wire(access_token: &str) -> Result<Wire> {
    let mut headers = Vec::with_capacity(128 + access_token.len());
    push_header(
        &mut headers,
        "Authorization",
        &format!("Bearer {access_token}"),
    );
    push_header(&mut headers, "Accept", "application/json");
    push_header(&mut headers, "User-Agent", USER_AGENT);
    Wire::new(headers)
}

/// Exchanges an authorization code for tokens.
async fn exchange_code(http: &Http, config: &RsoConfig, code: &str) -> Result<TokenResponse> {
    http.count_request();
    let wire = basic_wire(config)?;
    let value: Value = wire
        .post_form(
            Scope::Rso,
            endpoints::RSO_HOST,
            endpoints::rso_path::TOKEN,
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", config.redirect_uri.trim()),
            ],
        )
        .await?;
    parse_token_response(&value)
}

/// Exchanges a refresh token for a fresh access token.
async fn exchange_refresh(
    http: &Http,
    config: &RsoConfig,
    refresh_token: &str,
) -> Result<TokenResponse> {
    http.count_request();
    let wire = basic_wire(config)?;
    let value: Value = wire
        .post_form(
            Scope::Rso,
            endpoints::RSO_HOST,
            endpoints::rso_path::TOKEN,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
            ],
        )
        .await?;
    parse_token_response(&value)
}

/// Exchanges the access token for the entitlements JWT.
async fn fetch_entitlements(http: &Http, access_token: &str) -> Result<String> {
    http.count_request();
    let wire = bearer_wire(access_token)?;
    let value: Value = wire
        .post(
            Scope::Rso,
            endpoints::ENTITLEMENTS_HOST,
            endpoints::ENTITLEMENTS_TOKEN_PATH,
            &serde_json::json!({}),
        )
        .await?;
    parse_entitlements(&value)
}

/// Fetches the own Riot ID from the official account API.
async fn fetch_account(http: &Http, access_token: &str, region: &str) -> Result<Session> {
    http.count_request();
    let wire = bearer_wire(access_token)?;
    let host = endpoints::account_host(region);
    let value: Value = wire
        .get(Scope::Account, &host, endpoints::path::ACCOUNT_ME)
        .await?;
    parse_account(&value)
}

/// Extracts the authorization code from a deep-link callback URL.
///
/// The `state` parameter must echo the nonce [`begin_login`] generated;
/// anything else is dropped as a CSRF attempt. A Riot error answer
/// (`error=...`) is reported as a denied login.
pub fn parse_callback(url: &str, expected_state: &str) -> Result<String> {
    if query_param(url, "error").is_some() {
        return Err(Error::Shape("rso login denied"));
    }
    let state = query_param(url, "state").ok_or(Error::Shape("rso state missing"))?;
    if state != expected_state {
        return Err(Error::Shape("rso state mismatch"));
    }
    query_param(url, "code")
        .filter(|code| !code.is_empty())
        .ok_or(Error::Shape("rso code missing"))
}

/// Generates the CSRF nonce for one login attempt (16 random bytes, hex).
fn generate_state() -> Result<String> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| Error::Shape("rso nonce"))?;
    let mut out = String::with_capacity(32);
    for byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0F)]));
    }
    Ok(out)
}

/// Starts a login: stores the CSRF nonce and returns the authorize URL.
///
/// The caller (a Tauri command) opens the URL in the system browser; the
/// deep-link plugin delivers the callback to [`handle_callback`].
pub fn begin_login(shared: &Arc<Shared>) -> Result<String> {
    let (config, state) = {
        let mut rso = write(&shared.rso);
        if !rso.config.is_configured() {
            return Err(Error::NotConfigured("rso"));
        }
        let state = generate_state()?;
        rso.pending_state = Some(state.clone());
        rso.last_error.clear();
        (rso.config.clone(), state)
    };
    Ok(endpoints::rso_authorize_url(
        config.client_id.trim(),
        config.redirect_uri.trim(),
        config.scope_or_default(),
        &state,
    ))
}

/// Completes a login from the deep-link callback URL.
///
/// Runs the code exchange, the entitlements exchange and the account lookup,
/// persists the session, mirrors the credentials into `Shared::auth` and
/// publishes the own identity. Failures are recorded and reported through the
/// snapshot note instead of propagating into the deep-link handler.
pub async fn handle_callback(shared: &Arc<Shared>, url: &str) -> Result<()> {
    let result = complete_login(shared, url).await;
    if let Err(err) = &result {
        let mut rso = write(&shared.rso);
        rso.pending_state = None;
        rso.last_error = err.kind().to_string();
        drop(rso);
        shared.set_note(format!("sign-in failed ({})", err.kind()));
    }
    result
}

async fn complete_login(shared: &Arc<Shared>, url: &str) -> Result<()> {
    let (config, expected_state) = {
        let rso = read(&shared.rso);
        (rso.config.clone(), rso.pending_state.clone())
    };
    let expected = expected_state.ok_or(Error::Shape("rso login not started"))?;
    let code = parse_callback(url, &expected)?;
    let region = shared.region();

    let tokens = exchange_code(&shared.http, &config, &code).await?;
    let puuid = tokens
        .id_token
        .as_deref()
        .and_then(puuid_from_id_token)
        .ok_or(Error::MissingField {
            field: "sub",
            origin: "id_token",
        })?;
    let entitlements = fetch_entitlements(&shared.http, &tokens.access_token).await?;
    // The official account API is authoritative for the display name; the id
    // token only carries the PUUID. A lookup failure degrades to the PUUID,
    // which `Session::riot_id` renders on its own.
    let session = match fetch_account(&shared.http, &tokens.access_token, &region).await {
        Ok(session) if session.puuid == puuid => session,
        _ => Session {
            puuid: puuid.clone(),
            ..Session::default()
        },
    };
    let refresh_token = tokens.refresh_token.clone().ok_or(Error::MissingField {
        field: "refresh_token",
        origin: "/token",
    })?;

    let now = unix_now();
    let game_tokens = Tokens {
        access: tokens.access_token.clone(),
        entitlements,
        expires_at: now + tokens.expires_in - TOKEN_SAFETY_MARGIN,
    };
    let stored = StoredSession {
        refresh_token,
        puuid: session.puuid.clone(),
        game_name: session.game_name.clone(),
        tag_line: session.tag_line.clone(),
    };
    {
        let mut rso = write(&shared.rso);
        rso.pending_state = None;
        rso.last_error.clear();
        rso.tokens = game_tokens.clone();
        rso.session = Some(stored.clone());
    }
    if let Err(err) = crate::util::write_json_file(&shared.data_dir.join(SESSION_FILE), &stored) {
        eprintln!("valoradar: rso session save failed: {err}");
    }
    let key = source_key(&session.puuid);
    let name = session.riot_id();
    let own_puuid = session.puuid.clone();
    write(&shared.auth).apply(&key, session, game_tokens);
    shared.publish(|snapshot| {
        snapshot.self_puuid = own_puuid;
        snapshot.self_name = name;
        snapshot.note = "signed in".to_string();
    });
    Ok(())
}

/// Refreshes the RSO credentials when they are stale.
///
/// Returns `Ok(true)` when a signed-in session with fresh tokens exists,
/// `Ok(false)` when signed out (a rejected refresh token signs the user out),
/// and `Err` on transient failures worth retrying on the next cycle.
pub async fn ensure_fresh(shared: &Arc<Shared>, now: i64) -> Result<bool> {
    let (config, session, fresh) = {
        let rso = read(&shared.rso);
        (
            rso.config.clone(),
            rso.session.clone(),
            rso.tokens.is_fresh(now),
        )
    };
    let Some(session) = session else {
        return Ok(false);
    };
    if fresh {
        return Ok(true);
    }
    if !config.is_configured() {
        return Ok(false);
    }
    match refresh(shared, &config, &session, now).await {
        Ok(()) => Ok(true),
        Err(err) if err.is_unauthorized() || is_invalid_grant(&err) => {
            // The refresh token died: sign out so the UI offers a new login.
            sign_out(shared);
            Ok(false)
        }
        Err(err) => Err(err),
    }
}

/// True when the token endpoint rejected the grant itself (HTTP 400).
fn is_invalid_grant(err: &Error) -> bool {
    matches!(
        err,
        Error::Status {
            status: 400,
            scope: Scope::Rso,
            ..
        }
    )
}

/// Runs the refresh-token grant and stores the new credentials.
async fn refresh(
    shared: &Arc<Shared>,
    config: &RsoConfig,
    session: &StoredSession,
    now: i64,
) -> Result<()> {
    let tokens = exchange_refresh(&shared.http, config, &session.refresh_token).await?;
    let entitlements = fetch_entitlements(&shared.http, &tokens.access_token).await?;
    // A refresh answer may omit the refresh token (the old one stays valid)
    // and the id token (the account does not change); keep the stored values.
    let stored = StoredSession {
        refresh_token: tokens
            .refresh_token
            .clone()
            .unwrap_or_else(|| session.refresh_token.clone()),
        ..session.clone()
    };
    let game_tokens = Tokens {
        access: tokens.access_token,
        entitlements,
        expires_at: now + tokens.expires_in - TOKEN_SAFETY_MARGIN,
    };
    {
        let mut rso = write(&shared.rso);
        rso.tokens = game_tokens.clone();
        rso.session = Some(stored.clone());
    }
    if let Err(err) = crate::util::write_json_file(&shared.data_dir.join(SESSION_FILE), &stored) {
        eprintln!("valoradar: rso session save failed: {err}");
    }
    // Re-mirror into the shared store: profile and store commands can run
    // before the engine's next tick re-applies them.
    let key = source_key(&session.puuid);
    let identity = Session {
        puuid: session.puuid.clone(),
        game_name: session.game_name.clone(),
        tag_line: session.tag_line.clone(),
    };
    write(&shared.auth).apply(&key, identity, game_tokens);
    Ok(())
}

/// Current RSO credentials for the engine to mirror into `Shared::auth`.
pub fn credentials(shared: &Shared) -> Option<(String, Session, Tokens)> {
    let rso = read(&shared.rso);
    let session = rso.session.as_ref()?;
    if !rso.tokens.is_fresh(unix_now()) {
        return None;
    }
    let identity = Session {
        puuid: session.puuid.clone(),
        game_name: session.game_name.clone(),
        tag_line: session.tag_line.clone(),
    };
    Some((source_key(&session.puuid), identity, rso.tokens.clone()))
}

/// Drops the in-memory tokens so the next [`ensure_fresh`] refreshes them.
///
/// Called by the engine after a 401 from a game endpoint: the access token may
/// still look fresh locally while Riot has already rejected it.
pub fn expire_tokens(shared: &Shared) {
    write(&shared.rso).tokens = Tokens::default();
}

/// Signs the user out: drops the session, the tokens and the persisted file.
pub fn sign_out(shared: &Arc<Shared>) {
    {
        let mut rso = write(&shared.rso);
        rso.session = None;
        rso.tokens = Tokens::default();
        rso.pending_state = None;
        rso.last_error.clear();
    }
    write(&shared.auth).reset();
    if let Err(err) = std::fs::remove_file(shared.data_dir.join(SESSION_FILE)) {
        if err.kind() != std::io::ErrorKind::NotFound {
            eprintln!("valoradar: rso session remove failed: {err}");
        }
    }
    shared.publish(|snapshot| {
        snapshot.self_puuid.clear();
        snapshot.self_name.clear();
    });
}

/// Replaces the client configuration (write-only; secrets never leave Rust).
pub fn set_config(
    shared: &Arc<Shared>,
    client_id: &str,
    client_secret: &str,
    redirect_uri: &str,
) -> Result<()> {
    let scope = read(&shared.rso).config.scope.clone();
    let config = RsoConfig {
        client_id: client_id.trim().to_string(),
        client_secret: client_secret.trim().to_string(),
        redirect_uri: redirect_uri.trim().to_string(),
        scope: if scope.trim().is_empty() {
            DEFAULT_SCOPE.to_string()
        } else {
            scope
        },
    };
    if !config.is_configured() {
        return Err(Error::NotConfigured("rso"));
    }
    save_config(&shared.data_dir, &config)?;
    write(&shared.rso).config = config;
    Ok(())
}

/// Whether a config exists and whether a session is signed in. No secrets.
pub fn status(shared: &Shared) -> (bool, bool) {
    let rso = read(&shared.rso);
    (rso.config.is_configured(), rso.session.is_some())
}

/// Note published while the RSO source has no usable session.
pub fn signed_out_note(shared: &Shared) -> &'static str {
    if read(&shared.rso).config.is_configured() {
        "not signed in"
    } else {
        "rso not configured"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> RsoConfig {
        RsoConfig {
            client_id: "cid".into(),
            client_secret: "secret".into(),
            redirect_uri: "valoradar://rso-callback".into(),
            scope: String::new(),
        }
    }

    #[test]
    fn config_requires_every_field() {
        assert!(!RsoConfig::default().is_configured());
        assert!(config().is_configured());
        let mut partial = config();
        partial.client_secret = "  ".into();
        assert!(!partial.is_configured());
        let mut partial = config();
        partial.redirect_uri = String::new();
        assert!(!partial.is_configured());
    }

    #[test]
    fn empty_scope_falls_back_to_the_default() {
        assert_eq!(config().scope_or_default(), DEFAULT_SCOPE);
        let mut custom = config();
        custom.scope = "openid".into();
        assert_eq!(custom.scope_or_default(), "openid");
    }

    #[test]
    fn token_response_parsing_is_tolerant() {
        let value: Value = serde_json::from_str(
            r#"{"access_token":"at","refresh_token":"rt","id_token":"it","expires_in":600}"#,
        )
        .unwrap();
        let parsed = parse_token_response(&value).unwrap();
        assert_eq!(parsed.access_token, "at");
        assert_eq!(parsed.refresh_token.as_deref(), Some("rt"));
        assert_eq!(parsed.id_token.as_deref(), Some("it"));
        assert_eq!(parsed.expires_in, 600);

        // Refresh answers may omit the refresh and id tokens.
        let value: Value = serde_json::from_str(r#"{"access_token":"at2"}"#).unwrap();
        let parsed = parse_token_response(&value).unwrap();
        assert_eq!(parsed.refresh_token, None);
        assert_eq!(parsed.id_token, None);
        assert_eq!(parsed.expires_in, DEFAULT_EXPIRES_IN);

        // No access token is an error, never a panic.
        let value: Value = serde_json::from_str(r#"{"refresh_token":"rt"}"#).unwrap();
        assert!(parse_token_response(&value).is_err());
        assert!(parse_token_response(&Value::Null).is_err());
    }

    #[test]
    fn id_token_yields_the_puuid() {
        let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let jwt = format!("h.{}.s", engine.encode(br#"{"sub":"puuid-9"}"#));
        assert_eq!(puuid_from_id_token(&jwt).as_deref(), Some("puuid-9"));
        let no_sub = format!("h.{}.s", engine.encode(br#"{"aud":"x"}"#));
        assert_eq!(puuid_from_id_token(&no_sub), None);
        assert_eq!(puuid_from_id_token("garbage"), None);
        assert_eq!(puuid_from_id_token("a.!!!.s"), None);
    }

    #[test]
    fn entitlements_and_account_parsing() {
        let value: Value = serde_json::from_str(r#"{"entitlements_token":"jwt"}"#).unwrap();
        assert_eq!(parse_entitlements(&value).unwrap(), "jwt");
        assert!(parse_entitlements(&Value::Null).is_err());

        let value: Value =
            serde_json::from_str(r#"{"puuid":"p1","gameName":"Name","tagLine":"EUW"}"#).unwrap();
        let session = parse_account(&value).unwrap();
        assert_eq!(session.riot_id(), "Name#EUW");
        let value: Value = serde_json::from_str(r#"{"gameName":"Name"}"#).unwrap();
        assert!(parse_account(&value).is_err());
    }

    #[test]
    fn callback_requires_the_echoed_state() {
        let url = "valoradar://rso-callback?code=abc&state=nonce";
        assert_eq!(parse_callback(url, "nonce").unwrap(), "abc");
        assert!(parse_callback(url, "other").is_err());
        assert!(parse_callback("valoradar://rso-callback?code=abc", "nonce").is_err());
        assert!(parse_callback("valoradar://rso-callback?state=nonce", "nonce").is_err());
        assert!(parse_callback(
            "valoradar://rso-callback?error=access_denied&state=nonce",
            "nonce"
        )
        .is_err());
        assert!(parse_callback("not a url", "nonce").is_err());
    }

    #[test]
    fn nonces_are_unique_hex() {
        let a = generate_state().unwrap();
        let b = generate_state().unwrap();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn source_keys_are_namespaced() {
        assert_eq!(source_key("p1"), "rso:p1");
        let lockfile = crate::lockfile::Lockfile {
            port: 1,
            password: "p1".into(),
            pid: 1,
        };
        assert_ne!(source_key("p1"), crate::auth::lockfile_key(&lockfile));
    }

    #[test]
    fn config_round_trips_through_disk() {
        let dir = std::env::temp_dir().join(format!("valoradar-rso-{}", std::process::id()));
        let cfg = config();
        save_config(&dir, &cfg).unwrap();
        assert_eq!(load_config(&dir), cfg);
        std::fs::remove_dir_all(&dir).ok();
        // Missing and corrupt files yield the empty default.
        assert_eq!(load_config(&dir), RsoConfig::default());
    }
}
