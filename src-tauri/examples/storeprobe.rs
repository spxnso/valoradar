//! Read-only diagnostic for Riot API drift: replays the store's request path
//! against the live client and prints **status codes and response shapes
//! only — never tokens**. Run with the Riot client signed in:
//!
//! ```sh
//! cargo run --example storeprobe
//! ```
//!
//! It performs the same passive GETs/POST the app itself makes (lockfile read,
//! local session + entitlements, then pd requests) and compares the current
//! storefront path against the candidate v3 path, with MMR as a known-good
//! control. Useful when a Riot patch changes an endpoint or payload shape.

use serde_json::Value;
use valoradar_lib::auth;
use valoradar_lib::endpoints;
use valoradar_lib::http::{Http, LocalAuth, RiotAuth};
use valoradar_lib::lockfile;
use valoradar_lib::util::unix_now;

fn keys(value: &Value) -> String {
    match value {
        Value::Object(map) => map.keys().cloned().collect::<Vec<_>>().join(", "),
        Value::Array(items) => format!("array({} entries)", items.len()),
        other => format!("non-object: {other}"),
    }
}

fn report(label: &str, result: valoradar_lib::error::Result<Value>) {
    match result {
        Ok(value) => {
            println!("{label}: OK");
            println!("  top-level keys: {}", keys(&value));
            if let Some(panel) = value.get("SkinsPanelLayout") {
                println!("  SkinsPanelLayout keys: {}", keys(panel));
            }
        }
        Err(err) => println!("{label}: FAIL kind={} ({err})", err.kind()),
    }
}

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

    // Same client-version source the app uses: the on-disk assets cache.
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
    report(
        "CONTROL mmr GET",
        http.pd_get::<Value>(region, &endpoints::path::mmr_player(puuid), &riot)
            .await,
    );

    // The path the app currently uses, fetched with the wrong method on
    // purpose: v3 is POST-only, so this documents the failure mode.
    report(
        "storefront GET on the v3 path (expect FAIL)",
        http.pd_get::<Value>(region, &endpoints::path::storefront(puuid), &riot)
            .await,
    );

    // The current code path: POST with an empty JSON body.
    match http
        .pd_post::<Value, Value>(
            region,
            &endpoints::path::storefront(puuid),
            &riot,
            &serde_json::json!({}),
        )
        .await
    {
        Ok(value) => {
            println!("storefront POST (current code): OK");
            println!("  top-level keys: {}", keys(&value));
            // Structure only: offer/bundle field names, never account data.
            if let Some(offers) = value
                .pointer("/SkinsPanelLayout/SingleItemStoreOffers")
                .and_then(Value::as_array)
            {
                println!("  SingleItemStoreOffers: {} entries", offers.len());
                if let Some(first) = offers.first() {
                    println!("  first offer keys: {}", keys(first));
                    println!(
                        "  first offer Cost: {}",
                        keys(first.get("Cost").unwrap_or(&Value::Null))
                    );
                }
            }
            if let Some(bundle) = value.get("FeaturedBundle") {
                println!("  FeaturedBundle keys: {}", keys(bundle));
                if let Some(singular) = bundle.get("Bundle") {
                    println!("  FeaturedBundle.Bundle keys: {}", keys(singular));
                    if let Some(items) = singular.get("Items").and_then(Value::as_array) {
                        println!("  Bundle.Items: {} entries", items.len());
                        if let Some(first) = items.first() {
                            println!("  Bundle first item keys: {}", keys(first));
                        }
                    }
                }
                if let Some(bundles) = bundle.get("Bundles").and_then(Value::as_array) {
                    println!("  FeaturedBundle.Bundles: {} entries", bundles.len());
                    if let Some(first) = bundles.first() {
                        println!("  first bundle keys: {}", keys(first));
                        if let Some(items) = first.get("Items").and_then(Value::as_array) {
                            println!("  Bundles[0].Items: {} entries", items.len());
                            if let Some(item) = items.first() {
                                println!("  Bundles[0] first item keys: {}", keys(item));
                            }
                        }
                        if let Some(offers) = first.get("ItemOffers").and_then(Value::as_array) {
                            println!("  Bundles[0].ItemOffers: {} entries", offers.len());
                            if let Some(offer) = offers.first() {
                                println!("  Bundles[0] first ItemOffer keys: {}", keys(offer));
                            }
                        }
                    }
                }
            }
            for section in ["BonusStore", "AccessoryStore", "UpgradeCurrencyStore"] {
                if let Some(store) = value.get(section) {
                    println!("  {section} keys: {}", keys(store));
                }
            }
            if let Some(offers) = value
                .pointer("/BonusStore/BonusStoreOffers")
                .and_then(Value::as_array)
            {
                println!("  BonusStoreOffers: {} entries", offers.len());
                if let Some(first) = offers.first() {
                    println!("  first BonusStoreOffer keys: {}", keys(first));
                    if let Some(offer) = first.get("Offer") {
                        println!("  nested Offer keys: {}", keys(offer));
                    }
                }
            }
            if let Some(offers) = value
                .pointer("/SkinsPanelLayout/SingleItemStoreOffers")
                .and_then(Value::as_array)
            {
                if let Some(first) = offers.first() {
                    if let Some(cost) = first.get("Cost") {
                        println!("  daily offer Cost map keys: {}", keys(cost));
                    }
                    if let Some(rewards) = first.get("Rewards").and_then(Value::as_array) {
                        if let Some(reward) = rewards.first() {
                            println!("  daily offer Rewards[0] keys: {}", keys(reward));
                        }
                    }
                }
            }
        }
        Err(err) => println!(
            "storefront POST (current code): FAIL kind={} ({err})",
            err.kind()
        ),
    }

    match http
        .pd_get::<Value>(region, &endpoints::path::entitlements(puuid), &riot)
        .await
    {
        Ok(value) => {
            println!("entitlements GET: OK");
            if let Some(by_types) = value.get("EntitlementsByTypes") {
                println!("  EntitlementsByTypes keys: {}", keys(by_types));
                if let Some(first) = by_types.as_array().and_then(|a| a.first()) {
                    println!("  first entry keys: {}", keys(first));
                }
            }
        }
        Err(err) => println!("entitlements GET: FAIL kind={} ({err})", err.kind()),
    }
}
