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
pub const CLIENT_PLATFORM: &str = "ew0KCSJwbGF0Zm9ybVR5cGUiOiAiUEMiLA0KCSJwbGF0Zm9ybU9TIjogIldpbmRvd3MiLA0KCSJwbGF0Zm9ybU9TVmVyc2lvbiI6ICIxMC4wLjE5MDQyLjEuMjU2LjY0Yml0IiwNCgkicGxhdGZvcm1DaGlwc2V0IjogIkludGVsIiwNCgkicGxhdGZvcm1EZXZpY2VJZHMiOiBbDQoJCSJXaW4xMF9HZW51aW5lSW50ZWwoUikgNjRoDQoJXQ0KfQ0K";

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
    format!("https://pd.{}.a.pvp.net", shard_for(region_id))
}

/// Base URL of the game-state API for a region.
pub fn glz_base(region_id: &str) -> String {
    let spec = region(region_id);
    format!("https://glz-{}-1.{}.a.pvp.net", spec.id, spec.shard)
}

/// Base URL of the community static asset API.
pub const ASSETS_BASE: &str = "https://valorant-api.com";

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
    pub fn match_history(puuid: &str, count: usize) -> String {
        format!("/match-history/v1/players/{puuid}?startIndex=0&endIndex={count}")
    }

    /// Full detail (K/D/A, HS%) for one match.
    pub fn match_details(match_id: &str) -> String {
        format!("/match-details/v1/matches/{match_id}")
    }

    /// Riot ID resolution for a list of PUUIDs (POST, read-only lookup).
    pub const NAME_SERVICE: &str = "/name-service/v2/players";

    /// Latest Valorant client version.
    pub const VERSION: &str = "/v1/version";
    /// Playable agents with icons.
    pub const AGENTS: &str = "/v1/agents?isPlayableCharacter=true";
    /// Maps by uuid.
    pub const MAPS: &str = "/v1/maps";
    /// Competitive tier ladder.
    pub const COMPETITIVE_TIERS: &str = "/v1/competitivetiers";
}

/// Location of the Valorant lockfile.
pub fn lockfile_path() -> PathBuf {
    let program_data = std::env::var_os("PROGRAMDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:/ProgramData"));
    program_data
        .join("Riot Games")
        .join("Metadata")
        .join("valorant.lockfile")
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
            "/match-history/v1/players/abc?startIndex=0&endIndex=5"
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
    fn lockfile_path_targets_the_client_metadata_folder() {
        let path = lockfile_path().to_string_lossy().replace('\\', "/");
        assert!(
            path.ends_with("Riot Games/Metadata/valorant.lockfile"),
            "{path}"
        );
    }
}
