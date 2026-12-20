//! Single source of truth for every URL, base URL and path Valoradar touches.
//!
//! Nothing outside this module may contain a host name, a port or an API path.
//! All traffic is read-only: `GET` for state/rosters/stats, one `POST` to the
//! name service (a lookup with a PUUID list, no mutation).

use std::path::PathBuf;

/// Region identifiers accepted by the settings UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionSpec {
    /// Value stored in settings and used for the `glz-{region}-1` host.
    pub id: &'static str,
    /// Human label for the settings dropdown.
    pub label: &'static str,
    /// Shard used by the `pd.{shard}` and `glz` hosts.
    pub shard: &'static str,
}

/// Every region Riot exposes through the game servers.
pub const REGIONS: &[RegionSpec] = &[
    RegionSpec {
        id: "eu",
        label: "Europe",
        shard: "eu",
    },
    RegionSpec {
        id: "na",
        label: "North America",
        shard: "na",
    },
    RegionSpec {
        id: "ap",
        label: "Asia Pacific",
        shard: "ap",
    },
    RegionSpec {
        id: "kr",
        label: "Korea",
        shard: "kr",
    },
    RegionSpec {
        id: "br",
        label: "Brazil",
        shard: "na",
    },
    RegionSpec {
        id: "latam",
        label: "Latin America",
        shard: "na",
    },
    RegionSpec {
        id: "pbe",
        label: "Public Beta",
        shard: "pbe",
    },
];

/// Default region; the settings screen can change it.
pub const DEFAULT_REGION: &str = "eu";

/// Resolves a region id to its spec, falling back to the default region.
pub fn region(id: &str) -> &'static RegionSpec {
    REGIONS
        .iter()
        .find(|spec| spec.id.eq_ignore_ascii_case(id))
        .unwrap_or(&REGIONS[0])
}

/// Shard host component for a region id.
pub fn shard_for(id: &str) -> &'static str {
    region(id).shard
}

/// True when `id` names a supported region.
pub fn is_known_region(id: &str) -> bool {
    REGIONS.iter().any(|spec| spec.id.eq_ignore_ascii_case(id))
}

/// The base64 encoded `X-Riot-ClientPlatform` value (Windows PC).
///
/// The payload must decode to bare JSON: Riot's gateway answers `400
/// JSON_PARSE_ERROR` when the decoded document ends with whitespace, so the
/// trailing CRLF that tools often copy along is excluded here.
pub const CLIENT_PLATFORM: &str = "ew0KCSJwbGF0Zm9ybVR5cGUiOiAiUEMiLA0KCSJwbGF0Zm9ybU9TIjogIldpbmRvd3MiLA0KCSJwbGF0Zm9ybU9TVmVyc2lvbiI6ICIxMC4wLjE5MDQyLjEuMjU2LjY0Yml0IiwNCgkicGxhdGZvcm1DaGlwc2V0IjogIkludGVsIiwNCgkicGxhdGZvcm1EZXZpY2VJZHMiOiBbDQoJCSJXaW4xMF9HZW51aW5lSW50ZWwoUikgNjRoIg0KCV0NCn0=";

/// Fallback used when the valorant-api version endpoint is unreachable. Riot
/// accepts older client versions for player-data reads, so the app keeps
/// working instead of failing every remote call.
pub const CLIENT_VERSION_FALLBACK: &str = "release-09.00-shipping-1-1";

/// Base URL of the local client API.
pub fn local_base(port: u16) -> String {
    let mut base = String::with_capacity(22);
    base.push_str("https://127.0.0.1:");
    base.push_str(&port.to_string());
    base
}

/// Base URL of the player-data API for a region.
pub fn pd_base(region_id: &str) -> String {
    let mut base = String::with_capacity(28);
    base.push_str("https://");
    base.push_str(&pd_host(region_id));
    base
}

/// Host of the player-data API for a region.
pub fn pd_host(region_id: &str) -> String {
    format!("pd.{}.a.pvp.net", shard_for(region_id))
}

/// Base URL of the game-state API for a region.
pub fn glz_base(region_id: &str) -> String {
    let mut base = String::with_capacity(36);
    base.push_str("https://");
    base.push_str(&glz_host(region_id));
    base
}

/// Host of the game-state API for a region.
pub fn glz_host(region_id: &str) -> String {
    let spec = region(region_id);
    format!("glz-{}-1.{}.a.pvp.net", spec.id, spec.shard)
}

/// Base URL of the community static asset API.
pub const ASSETS_BASE: &str = "https://valorant-api.com";

/// Base URL of the community stats API used for global player search.
///
/// Optional and user-keyed: every call is skipped unless the user pasted a key
/// in settings. See [`henrik`] for the rate-limit contract.
pub const HENRIK_BASE: &str = "https://api.henrikdev.xyz";

/// Static update manifest on GitHub Releases. Fetched by the updater plugin
/// from Rust only — the frontend never sees the URL. tauri-action regenerates
/// `latest.json` (version, notes, platform URL + signature) on every tag.
pub const UPDATE_MANIFEST: &str =
    "https://github.com/spxnso/valoradar/releases/latest/download/latest.json";

/// The only host links in the rendered release notes may open. The notes are
/// remote markdown, so the link opener allowlists this host over https.
pub const RELEASE_NOTES_HOST: &str = "github.com";

/// Paths of the community stats API. Kept apart from [`path`] because they are
/// not Riot endpoints and must never be mixed with them.
pub mod henrik_path {
    /// Resolves a Riot ID to an account (`name`, `tag`).
    pub fn account(name: &str, tag: &str) -> String {
        format!("/valorant/v1/account/{name}/{tag}")
    }

    /// Current and peak rank plus RR for an account.
    pub fn mmr(region: &str, name: &str, tag: &str) -> String {
        format!("/valorant/v2/mmr/{region}/pc/{name}/{tag}")
    }

    /// Stored matches (agent, map, K/D, HS%) for an account.
    pub fn stored_matches(region: &str, name: &str, tag: &str) -> String {
        format!("/valorant/v1/stored-matches/{region}/{name}/{tag}?size=20")
    }
}

/// Host of Riot Sign-On (RSO): authorize, token and userinfo.
pub const RSO_HOST: &str = "auth.riotgames.com";
/// Host that exchanges an RSO access token for the entitlements JWT.
pub const ENTITLEMENTS_HOST: &str = "entitlements.auth.riotgames.com";
/// RSO paths.
pub mod rso_path {
    /// Authorization endpoint, opened in the system browser.
    pub const AUTHORIZE: &str = "/authorize";
    /// Authorization-code and refresh-token exchange.
    pub const TOKEN: &str = "/token";
    /// Access-token userinfo (`sub` is the PUUID).
    pub const USERINFO: &str = "/userinfo";
}
/// Entitlements exchange path on [`ENTITLEMENTS_HOST`].
pub const ENTITLEMENTS_TOKEN_PATH: &str = "/api/token/v1";

/// Builds the RSO authorization URL opened in the system browser.
///
/// `state` is the CSRF nonce the deep-link callback must echo back. The scope
/// defaults to `openid offline_access` in [`crate::rso`]; `openid` is required,
/// `offline_access` is what makes refresh tokens issued at all.
pub fn rso_authorize_url(client_id: &str, redirect_uri: &str, scope: &str, state: &str) -> String {
    let query = crate::util::form_encode(&[
        ("client_id", client_id),
        ("redirect_uri", redirect_uri),
        ("response_type", "code"),
        ("scope", scope),
        ("state", state),
    ]);
    format!("https://{RSO_HOST}{}?{query}", rso_path::AUTHORIZE)
}

/// Cluster of the official account API for a region id.
///
/// The account API answers identical data from every cluster, so this only
/// picks the closest one; PBE rides on the Americas cluster.
pub fn account_cluster(region_id: &str) -> &'static str {
    match shard_for(region_id) {
        "eu" => "europe",
        "ap" | "kr" => "asia",
        _ => "americas",
    }
}

/// Host of the official account API for a region (`{cluster}.api.riotgames.com`).
pub fn account_host(region_id: &str) -> String {
    format!("{}.api.riotgames.com", account_cluster(region_id))
}

/// Paths, all rooted so they can be appended to a base URL directly.
pub mod path {
    /// Own session (Riot ID + PUUID), local API.
    pub const CHAT_SESSION: &str = "/chat/v1/session";
    /// Access + entitlements tokens, local API.
    pub const ENTITLEMENTS: &str = "/entitlements/v1/token";

    /// Agent-select presence for a PUUID.
    pub fn pregame_player(puuid: &str) -> String {
        format!("/pregame/v1/players/{puuid}")
    }

    /// Live-match presence for a PUUID.
    pub fn coregame_player(puuid: &str) -> String {
        format!("/core-game/v1/players/{puuid}")
    }

    /// Full agent-select lobby (10 players, no names).
    pub fn pregame_match(match_id: &str) -> String {
        format!("/pregame/v1/matches/{match_id}")
    }

    /// Full live match (10 players).
    pub fn coregame_match(match_id: &str) -> String {
        format!("/core-game/v1/matches/{match_id}")
    }

    /// Rank, RR and account level for a PUUID.
    pub fn mmr_player(puuid: &str) -> String {
        format!("/mmr/v1/players/{puuid}")
    }

    /// Last N competitive RR updates for a PUUID.
    pub fn mmr_competitive_updates(puuid: &str, size: usize) -> String {
        format!("/mmr/v1/players/{puuid}/competitiveupdates?size={size}")
    }

    /// Last N match ids for a PUUID.
    ///
    /// Riot refuses a window wider than 20 (HTTP 400; verified 2026-12-19
    /// with `cargo run --example historyprobe`: 10 and 20 answer, 30 does
    /// not), so callers must keep `count` at or under 20 — the own-profile
    /// refresh pages through the whole history with [`match_history_page`].
    pub fn match_history(puuid: &str, count: usize) -> String {
        match_history_page(puuid, 0, count)
    }

    /// One page of match ids: `startIndex..endIndex`, window at most 20.
    /// Pages are newest-first, so paging walks back through the account's
    /// whole history.
    pub fn match_history_page(puuid: &str, start_index: usize, end_index: usize) -> String {
        // Riot serves match history under `/history/`; the older `/players/`
        // form answers 404 RESOURCE_NOT_FOUND.
        format!("/match-history/v1/history/{puuid}?startIndex={start_index}&endIndex={end_index}")
    }

    /// Full detail (K/D/A, HS%) for one match.
    pub fn match_details(match_id: &str) -> String {
        format!("/match-details/v1/matches/{match_id}")
    }

    /// Current player card, title and sprays for a PUUID.
    pub fn player_loadout(puuid: &str) -> String {
        format!("/personalization/v1/players/{puuid}/playerloadout")
    }

    /// Riot ID resolution for a list of PUUIDs (POST, read-only lookup).
    pub const NAME_SERVICE: &str = "/name-service/v2/players";

    /// Own account (gameName, tagLine, PUUID) on the official account API.
    /// Authenticated with the RSO access token, not the game tokens.
    pub const ACCOUNT_ME: &str = "/riot/account/v1/accounts/me";

    /// Latest Valorant client version.
    pub const VERSION: &str = "/v1/version";
    /// Playable agents with icons.
    /// Every agent entry, deliberately **including** the non-playable clones
    /// Riot adds for modes like Ability Draft Arena: a live match reports those
    /// ids as `characterId`, and filtering them out left the agent column
    /// blank (`?`) for every player in the lobby.
    pub const AGENTS: &str = "/v1/agents";
    /// Maps by uuid.
    pub const MAPS: &str = "/v1/maps";
    /// Competitive tier ladder.
    pub const COMPETITIVE_TIERS: &str = "/v1/competitivetiers";
    /// Player cards (profile art).
    pub const PLAYER_CARDS: &str = "/v1/playercards";
    /// Weapons (names, kill icons and the skin/level tree the store needs).
    pub const WEAPONS: &str = "/v1/weapons";
    /// Store bundles (names + art).
    pub const BUNDLES: &str = "/v1/bundles";

    /// Daily storefront: four offers, featured bundle and the Night Market.
    ///
    /// Riot removed the v2 `GET` (it answers 404 since late 2026). The v3
    /// endpoint is a `POST` with an empty JSON body and carries the offer
    /// costs inline, so the separate price list endpoint is gone as well.
    pub fn storefront(puuid: &str) -> String {
        format!("/store/v3/storefront/{puuid}")
    }

    /// Items the account already owns.
    pub fn entitlements(puuid: &str) -> String {
        format!("/store/v1/entitlements/{puuid}")
    }
}

/// Classic game-scoped lockfile location.
pub fn lockfile_path() -> PathBuf {
    let program_data = dir("PROGRAMDATA").unwrap_or_else(|| PathBuf::from("C:/ProgramData"));
    program_data
        .join("Riot Games")
        .join("Metadata")
        .join("valorant.lockfile")
}

/// Every place the client is known to publish its local API lockfile.
///
/// Current clients serve the whole local API from the Riot Client process and
/// advertise it in `%LOCALAPPDATA%\Riot Games\Riot Client\Config\lockfile`; older
/// builds wrote a game-scoped file under `%PROGRAMDATA%\Riot Games\Metadata`.
/// The classic path stays first so it keeps precedence on installs that still
/// write it.
pub fn lockfile_paths() -> Vec<PathBuf> {
    let mut paths = Vec::with_capacity(4);
    if let Some(program_data) = dir("PROGRAMDATA") {
        let metadata = program_data.join("Riot Games").join("Metadata");
        paths.push(metadata.join("valorant.lockfile"));
        paths.push(metadata.join("riotclient.lockfile"));
        paths.push(metadata.join("Riot Client").join("lockfile"));
    }
    if let Some(local) = dir("LOCALAPPDATA") {
        paths.push(
            local
                .join("Riot Games")
                .join("Riot Client")
                .join("Config")
                .join("lockfile"),
        );
    }
    if paths.is_empty() {
        paths.push(lockfile_path());
    }
    paths
}

fn dir(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bases_are_https_and_region_aware() {
        assert_eq!(local_base(52123), "https://127.0.0.1:52123");
        assert_eq!(pd_base("eu"), "https://pd.eu.a.pvp.net");
        assert_eq!(glz_base("eu"), "https://glz-eu-1.eu.a.pvp.net");
        // Brazil and LATAM live on the NA shard but their own game-state host.
        assert_eq!(pd_base("br"), "https://pd.na.a.pvp.net");
        assert_eq!(glz_base("br"), "https://glz-br-1.na.a.pvp.net");
        assert_eq!(glz_base("latam"), "https://glz-latam-1.na.a.pvp.net");
    }

    #[test]
    fn every_region_produces_valid_bases() {
        for spec in REGIONS {
            let pd = pd_base(spec.id);
            let glz = glz_base(spec.id);
            assert!(pd.starts_with("https://pd."), "{pd}");
            assert!(pd.ends_with(".a.pvp.net"), "{pd}");
            assert!(glz.starts_with("https://glz-"), "{glz}");
            assert!(glz.ends_with(".a.pvp.net"), "{glz}");
            assert!(glz.contains(&format!("glz-{}-1.", spec.id)), "{glz}");
        }
    }

    #[test]
    fn unknown_region_falls_back_to_default() {
        assert_eq!(region("nope").id, DEFAULT_REGION);
        assert!(!is_known_region("antarctica"));
        assert!(is_known_region("EU"));
    }

    #[test]
    fn paths_embed_ids_and_look_rooted() {
        assert_eq!(path::pregame_player("abc"), "/pregame/v1/players/abc");
        assert_eq!(path::coregame_match("m1"), "/core-game/v1/matches/m1");
        assert_eq!(
            path::mmr_competitive_updates("abc", 5),
            "/mmr/v1/players/abc/competitiveupdates?size=5"
        );
        assert_eq!(
            path::match_history("abc", 5),
            "/match-history/v1/history/abc?startIndex=0&endIndex=5"
        );
        assert_eq!(
            path::match_history_page("abc", 20, 40),
            "/match-history/v1/history/abc?startIndex=20&endIndex=40"
        );
        for p in [
            path::CHAT_SESSION,
            path::ENTITLEMENTS,
            path::NAME_SERVICE,
            path::VERSION,
            path::AGENTS,
            path::MAPS,
            path::COMPETITIVE_TIERS,
        ] {
            assert!(p.starts_with('/'), "{p}");
        }
    }

    #[test]
    fn rso_urls_and_account_clusters_are_well_formed() {
        let url = rso_authorize_url(
            "cid",
            "valoradar://rso-callback",
            "openid offline_access",
            "s3cret",
        );
        assert!(
            url.starts_with("https://auth.riotgames.com/authorize?"),
            "{url}"
        );
        assert!(url.contains("client_id=cid"), "{url}");
        assert!(
            url.contains("redirect_uri=valoradar%3A%2F%2Frso-callback"),
            "{url}"
        );
        assert!(url.contains("response_type=code"), "{url}");
        assert!(url.contains("scope=openid+offline_access"), "{url}");
        assert!(url.contains("state=s3cret"), "{url}");
        assert_eq!(account_cluster("eu"), "europe");
        assert_eq!(account_cluster("na"), "americas");
        assert_eq!(account_cluster("br"), "americas");
        assert_eq!(account_cluster("latam"), "americas");
        assert_eq!(account_cluster("pbe"), "americas");
        assert_eq!(account_cluster("ap"), "asia");
        assert_eq!(account_cluster("kr"), "asia");
        assert_eq!(account_host("eu"), "europe.api.riotgames.com");
        assert!(path::ACCOUNT_ME.starts_with("/riot/account/"));
        assert_eq!(ENTITLEMENTS_TOKEN_PATH, "/api/token/v1");
    }

    #[test]
    fn client_platform_is_base64_json() {
        use base64::Engine as _;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(CLIENT_PLATFORM)
            .unwrap_or_default();
        let text = String::from_utf8_lossy(&decoded);
        assert!(text.contains("platformType"), "{text}");
        assert!(text.contains("Windows"), "{text}");
    }

    #[test]
    fn client_platform_payload_is_bare_json() {
        use base64::Engine as _;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(CLIENT_PLATFORM)
            .expect("platform header must be valid base64");
        let text = std::str::from_utf8(&decoded).expect("platform header must be UTF-8");
        // Riot's gateway rejects a decoded document with trailing whitespace
        // (400 JSON_PARSE_ERROR), which silently breaks every remote call.
        assert!(
            text.ends_with('}'),
            "no trailing whitespace allowed: {text:?}"
        );
        let parsed: serde_json::Value = serde_json::from_str(text).expect("must be JSON");
        assert_eq!(parsed["platformType"], "PC");
        assert_eq!(parsed["platformOS"], "Windows");
    }

    #[test]
    fn lockfile_path_targets_the_client_metadata_folder() {
        let path = lockfile_path().to_string_lossy().replace('\\', "/");
        assert!(
            path.ends_with("Riot Games/Metadata/valorant.lockfile"),
            "{path}"
        );
    }

    #[test]
    fn lockfile_candidates_cover_both_client_layouts() {
        let paths: Vec<String> = lockfile_paths()
            .iter()
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .collect();
        assert_eq!(
            paths.first().map(String::as_str),
            Some(&*lockfile_path().to_string_lossy().replace('\\', "/")),
            "the classic game-scoped lockfile keeps precedence: {paths:?}"
        );
        assert!(
            paths
                .iter()
                .any(|path| path.ends_with("Riot Client/Config/lockfile")),
            "the Riot Client lockfile must be scanned: {paths:?}"
        );
        assert!(
            paths.iter().all(|path| path.ends_with("lockfile")),
            "{paths:?}"
        );
    }
}
