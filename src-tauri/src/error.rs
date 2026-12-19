//! Error type shared by every backend module.
//!
//! Every fallible operation returns [`Error`]; callers decide whether a failure
//! is fatal (configuration/IO) or something to degrade over silently ("unknown"
//! rank in the UI). No module may panic on remote data.

/// Scope of an HTTP request, used only for error messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// `https://127.0.0.1:{port}` - the Valorant client's local API.
    Local,
    /// `https://pd.{shard}.a.pvp.net` - player data (MMR, match history).
    Pd,
    /// `https://glz-{region}-1.{shard}.a.pvp.net` - game state and rosters.
    Glz,
    /// `https://valorant-api.com` - static assets.
    Assets,
    /// `https://auth.riotgames.com` / `entitlements.auth.riotgames.com` - Riot Sign-On.
    Rso,
    /// `https://{cluster}.api.riotgames.com` - the official account API.
    Account,
}

impl Scope {
    /// Short label used in error messages.
    const fn label(self) -> &'static str {
        match self {
            Self::Local => "local api",
            Self::Pd => "pd api",
            Self::Glz => "glz api",
            Self::Assets => "valorant-api",
            Self::Rso => "rso api",
            Self::Account => "riot account api",
        }
    }
}

impl std::fmt::Display for Scope {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.label())
    }
}

/// All errors Valoradar can produce.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("http transport error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("lockfile not found: {path}")]
    LockfileMissing { path: String },
    #[error("lockfile malformed: {reason}")]
    LockfileMalformed { reason: String },
    #[error("{scope} returned HTTP {status} for {path}")]
    Status {
        scope: Scope,
        status: u16,
        path: String,
    },
    #[error("field `{field}` missing in {origin}")]
    MissingField {
        field: &'static str,
        // Named `origin`, not `source`: thiserror treats `source` as a nested error.
        origin: &'static str,
    },
    #[error("no session available")]
    NoSession,
    #[error("not configured: {0}")]
    NotConfigured(&'static str),
    #[error("unexpected response shape for {0}")]
    Shape(&'static str),
    #[error("static assets unavailable: {0}")]
    Assets(String),
    #[error("update failed: {0}")]
    Update(String),
    #[error("http request for {path} timed out")]
    Timeout { path: String },
}

impl Error {
    /// Builds an HTTP status error.
    pub fn status(scope: Scope, status: u16, path: impl Into<String>) -> Self {
        Self::Status {
            scope,
            status,
            path: path.into(),
        }
    }

    /// 404 usually means "not in an agent select / match", not a failure.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::Status { status: 404, .. })
    }

    /// 401/403 means the cached tokens went stale.
    pub fn is_unauthorized(&self) -> bool {
        matches!(
            self,
            Self::Status {
                status: 401 | 403,
                ..
            }
        )
    }

    /// Failures worth retrying on a later poll cycle.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Status { status, .. } => *status >= 500 || *status == 429,
            Self::Http(err) => err.is_timeout() || err.is_connect(),
            Self::Timeout { .. } => true,
            _ => false,
        }
    }

    /// Short, allocation-free label for logs and the diagnostics panel.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Http(_) => "http",
            Self::Json(_) => "json",
            Self::Io(_) => "io",
            Self::LockfileMissing { .. } => "lockfile-missing",
            Self::LockfileMalformed { .. } => "lockfile-malformed",
            Self::Status { .. } => "status",
            Self::MissingField { .. } => "missing-field",
            Self::NoSession => "no-session",
            Self::NotConfigured(_) => "not-configured",
            Self::Shape(_) => "shape",
            Self::Assets(_) => "assets",
            Self::Update(_) => "update",
            Self::Timeout { .. } => "timeout",
        }
    }
}

impl Error {
    /// The scope label, for compact log lines.
    pub fn scope_label(&self) -> Option<&'static str> {
        match self {
            Self::Status { scope, .. } => Some(scope.label()),
            _ => None,
        }
    }
}

/// Convenience alias used across the crate.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_found_and_unauthorized_classification() {
        let missing = Error::status(Scope::Glz, 404, "/pregame/v1/players/x");
        assert!(missing.is_not_found());
        assert!(!missing.is_unauthorized());

        let expired = Error::status(Scope::Pd, 401, "/mmr/v1/players/x");
        assert!(expired.is_unauthorized());
        assert!(!expired.is_not_found());
    }

    #[test]
    fn transient_covers_server_errors_and_rate_limits() {
        assert!(Error::status(Scope::Pd, 503, "/mmr").is_transient());
        assert!(Error::status(Scope::Pd, 429, "/mmr").is_transient());
        assert!(!Error::status(Scope::Pd, 400, "/mmr").is_transient());
    }

    #[test]
    fn rso_scopes_and_not_configured_have_labels() {
        assert_eq!(
            Error::status(Scope::Rso, 400, "/token").scope_label(),
            Some("rso api")
        );
        assert_eq!(
            Error::status(Scope::Account, 403, "/riot/account/v1/accounts/me").scope_label(),
            Some("riot account api")
        );
        assert_eq!(Error::NotConfigured("rso").kind(), "not-configured");
    }

    #[test]
    fn status_message_names_scope_and_path() {
        let err = Error::status(Scope::Assets, 502, "/v1/agents");
        assert_eq!(
            err.to_string(),
            "valorant-api returned HTTP 502 for /v1/agents"
        );
        assert_eq!(err.kind(), "status");
        assert_eq!(err.scope_label(), Some("valorant-api"));
    }
}
