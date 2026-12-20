//! Read-only diagnostic for match-history drift: replays the profile's
//! history request against the live client at several `endIndex` values and
//! prints **status codes and id counts only — never tokens or match data**.
//! Run with the Riot client signed in:
//!
//! ```sh
//! cargo run --example historyprobe
//! ```

use serde_json::Value;
use valoradar_lib::auth;
use valoradar_lib::endpoints;
use valoradar_lib::http::{Http, LocalAuth, RiotAuth};
use valoradar_lib::lockfile;
use valoradar_lib::util::unix_now;

#[tokio::main]
async fn main() {
    let now = unix_now();
    let lockfile = match lockfile::read().await {
        Ok(lf) => lf,
        Err(err) => {
            println!("lockfile: FAIL kind={} ({err})", err.kind());
            return;
        }
    };
    println!("lockfile: OK (port {})", lockfile.port);

    let local = match LocalAuth::new(&lockfile.password) {
        Ok(auth) => auth,
        Err(err) => {
            println!("local auth: FAIL ({err})");
            return;
        }
    };
    let http = match Http::new() {
        Ok(http) => http,
        Err(err) => {
            println!("http: FAIL ({err})");
            return;
        }
    };

    let session = match auth::fetch_session(&http, lockfile.port, &local).await {
        Ok(session) => session,
        Err(err) => {
            println!("session: FAIL kind={} ({err})", err.kind());
            return;
        }
    };
    println!("session: OK (puuid {} chars)", session.puuid.len());

    let tokens = match auth::fetch_tokens(&http, lockfile.port, &local, now).await {
        Ok(tokens) => tokens,
        Err(err) => {
            println!("tokens: FAIL kind={} ({err})", err.kind());
            return;
        }
    };
    println!("tokens: OK");

    let client_version = std::env::var_os("APPDATA")
        .map(|appdata| {
            std::path::PathBuf::from(appdata)
                .join("app.valoradar.desktop")
                .join("assets.json")
        })
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|json| {
            json.pointer("/assets/clientVersion")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .filter(|version| !version.is_empty())
        .unwrap_or_else(|| endpoints::CLIENT_VERSION_FALLBACK.to_string());
    println!("client version: {client_version}");

    let riot = match RiotAuth::new(&tokens.access, &tokens.entitlements, &client_version) {
        Ok(auth) => auth,
        Err(err) => {
            println!("riot auth: FAIL ({err})");
            return;
        }
    };

    let region = "eu";
    let puuid = &session.puuid;

    // Control: MMR is known to work in the running app.
    match http
        .pd_get::<Value>(region, &endpoints::path::mmr_player(puuid), &riot)
        .await
    {
        Ok(_) => println!("CONTROL mmr GET: OK"),
        Err(err) => println!("CONTROL mmr GET: FAIL kind={} ({err})", err.kind()),
    }

    // The history request at several endIndex values: the app used 10
    // before, 30 since the history grew.
    for count in [10usize, 20, 30] {
        let path = endpoints::path::match_history(puuid, count);
        match http.pd_get::<Value>(region, &path, &riot).await {
            Ok(value) => {
                let ids = valoradar_lib::stats::parse_match_history(&value);
                let raw_len = value
                    .get("History")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0);
                println!(
                    "history endIndex={count}: OK (History array {raw_len}, parsed {} ids)",
                    ids.len()
                );
            }
            Err(err) => println!("history endIndex={count}: FAIL kind={} ({err})", err.kind()),
        }
    }

    // Paging: can older matches be reached with startIndex windows?
    for (start, end) in [(20usize, 40usize), (40, 60), (0, 100)] {
        let path = endpoints::path::match_history_page(puuid, start, end);
        match http.pd_get::<Value>(region, &path, &riot).await {
            Ok(value) => {
                let ids = valoradar_lib::stats::parse_match_history(&value);
                println!("history page {start}..{end}: OK ({} ids)", ids.len());
            }
            Err(err) => println!(
                "history page {start}..{end}: FAIL kind={} ({err})",
                err.kind()
            ),
        }
    }

    // Walk the whole history in pages of 20 to count the account's matches
    // (capped at 100 pages = 2000 matches; read-only GETs).
    let mut total = 0usize;
    for page in 0..100usize {
        let path = endpoints::path::match_history_page(puuid, page * 20, page * 20 + 20);
        match http.pd_get::<Value>(region, &path, &riot).await {
            Ok(value) => {
                let ids = valoradar_lib::stats::parse_match_history(&value);
                if ids.is_empty() {
                    println!("history walk: page {page} empty — total {total} matches");
                    break;
                }
                total += ids.len();
                if ids.len() < 20 {
                    println!("history walk: last partial page — total {total} matches");
                    break;
                }
            }
            Err(err) => {
                println!("history walk: page {page} FAIL kind={} ({err})", err.kind());
                break;
            }
        }
    }

    // Control for the RR history length: how large can size go?
    for size in [20usize, 30, 100] {
        let path = endpoints::path::mmr_competitive_updates(puuid, size);
        match http.pd_get::<Value>(region, &path, &riot).await {
            Ok(value) => {
                let points = valoradar_lib::stats::parse_rr_history(&value);
                println!(
                    "competitiveupdates size={size}: OK ({} points)",
                    points.len()
                );
            }
            Err(err) => {
                println!(
                    "competitiveupdates size={size}: FAIL kind={} ({err})",
                    err.kind()
                )
            }
        }
    }
}
