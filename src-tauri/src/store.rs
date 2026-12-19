//! Storefront: daily offers, the featured bundle and the Night Market.
//!
//! Sources (all read-only):
//! * `pd POST /store/v3/storefront/{puuid}` with an empty JSON body —
//!   `SkinsPanelLayout` (four daily offers with inline `Cost`, and the
//!   rotation timer), `FeaturedBundle` and `BonusStore` (the Night Market;
//!   the offers list is empty outside an event). Riot removed the v2 `GET`
//!   and the `/store/v1/prices` list in late 2026 (both answer 404 now);
//!   v3 carries the costs inline, so no separate price request is needed.
//! * `pd GET /store/v1/entitlements/{puuid}` — everything the account
//!   already owns, grouped as `EntitlementsByTypes[].Entitlements[]`.
//!
//! Two shape details cost real debugging time and are handled explicitly:
//!
//! 1. **Offers are skin levels, not skins.** `OfferID` is a *level* uuid
//!    (`.../levels/1`), so resolving names and art goes through
//!    [`crate::assets::Skin`], which is keyed by level and names the parent. A
//!    plain skin lookup renders every card blank.
//! 2. **Bundle prices prefer the payload's totals.** v3 carries
//!    `TotalDiscountedCost`/`TotalBaseCost`/`TotalDiscountPercent`; when they
//!    are absent the price is summed from the per-item
//!    `BasePrice`/`DiscountedPrice` fields and left `0` (a dash) when the
//!    payload carries neither, instead of inventing a number the player is
//!    not actually charged.
//!
//! The storefront is cached until Riot's own rotation timer runs out, so
//! reopening the page inside a rotation costs zero requests.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::assets::Assets;
use crate::endpoints;
use crate::error::{Error, Result};
use crate::http::RiotAuth;
use crate::shared::{read, Shared};
use crate::util::{json_i64, json_path, json_str, read_json_file, unix_now, write_json_file};

/// Currency uuid Riot uses for Valorant Points.
pub const VP: &str = "85ad13f7-3d1b-5128-9eb2-7cd8ee0b5741";
/// Cache file in the app data directory.
pub const STORE_FILE: &str = "store.json";
/// Cache schema; bump when [`StoreView`] changes shape.
const SCHEMA: u32 = 1;

/// One offer card: a skin, a price and whether the account owns it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct StoreItem {
    /// Offer id (the skin **level** uuid).
    pub id: String,
    /// Skin name, empty when the CDN has no entry for the level.
    pub name: String,
    /// Skin art URL.
    pub icon: String,
    /// What the player pays, in VP; `0` when the payload carries no price.
    pub price: i64,
    /// Pre-discount price in VP; `0` when there is no discount.
    pub base_price: i64,
    /// Discount percentage (0 when there is none).
    pub discount: i64,
    /// True when the account already owns the item.
    pub owned: bool,
}

/// The featured bundle of the current rotation.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct BundleView {
    /// Bundle uuid.
    pub id: String,
    /// Bundle name, empty when the CDN has no entry.
    pub name: String,
    /// Wide art.
    pub icon: String,
    /// Total price in VP; `0` when the payload carries none.
    pub price: i64,
    /// Pre-discount total in VP; `0` when there is no discount.
    pub base_price: i64,
    /// Discount percentage (0 when there is none).
    pub discount: i64,
    /// Number of items in the bundle.
    pub items: i64,
    /// How many of those items the account already owns.
    pub owned: i64,
}

/// Everything the store page renders, in one payload.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct StoreView {
    /// The four daily offers.
    pub offers: Vec<StoreItem>,
    /// Featured bundle, when the rotation has one.
    pub bundle: Option<BundleView>,
    /// Unix seconds when the featured bundle leaves the store (0 when none).
    pub bundle_ends_at: i64,
    /// Night Market offers; empty outside an event.
    pub night_market: Vec<StoreItem>,
    /// Unix seconds when the Night Market closes (0 when absent).
    pub night_market_ends_at: i64,
    /// Unix seconds when the daily offers rotate.
    pub expires_at: i64,
    /// Unix seconds of the last successful fetch.
    pub fetched_at: i64,
    /// Total items owned in the storefront's bundles (diagnostics line).
    pub owned_count: i64,
    /// Non-fatal note, e.g. `prices` when only the price list failed.
    pub note: String,
}

impl StoreView {
    /// True when the daily rotation is still running at `now`.
    pub fn is_fresh(&self, now: i64) -> bool {
        !self.offers.is_empty() && now < self.expires_at
    }
}

/// An offer with its raw prices, before names and ownership are resolved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawOffer {
    /// Offer id (skin level uuid).
    pub id: String,
    /// Cost in VP, 0 when unknown.
    pub price: i64,
    /// Pre-discount cost, 0 when there is no discount.
    pub base_price: i64,
    /// Discount percentage.
    pub discount: i64,
}

/// Reads the VP cost out of a `Cost`/`DiscountCosts` map.
///
/// The map is keyed by currency uuid; the VP entry wins, and a single unknown
/// currency is accepted so a payload change does not blank every price.
pub fn vp_cost(cost: Option<&Value>) -> i64 {
    let Some(map) = cost.and_then(Value::as_object) else {
        return 0;
    };
    if let Some(value) = map.get(VP).and_then(Value::as_i64) {
        return value;
    }
    if map.len() == 1 {
        return map.values().next().and_then(Value::as_i64).unwrap_or(0);
    }
    0
}

/// Parses `SkinsPanelLayout`: the four daily offers and the rotation timer.
pub fn parse_daily(value: &Value) -> (Vec<RawOffer>, i64) {
    let Some(layout) = json_path(value, &["SkinsPanelLayout"]) else {
        return (Vec::new(), 0);
    };
    let seconds = json_i64(layout, "SingleItemOffersRemainingDurationInSeconds").unwrap_or(0);
    let mut offers = Vec::with_capacity(4);
    let Some(entries) = layout
        .get("SingleItemStoreOffers")
        .and_then(Value::as_array)
    else {
        // Older payloads carry a bare id list without costs; the price list
        // covers those.
        if let Some(ids) = layout.get("SingleItemOffers").and_then(Value::as_array) {
            for id in ids.iter().filter_map(Value::as_str) {
                offers.push(RawOffer {
                    id: id.to_string(),
                    ..RawOffer::default()
                });
            }
        }
        return (offers, seconds);
    };
    for entry in entries {
        let Some(id) = json_str(entry, "OfferID") else {
            continue;
        };
        offers.push(RawOffer {
            id,
            price: vp_cost(entry.get("Cost")),
            ..RawOffer::default()
        });
    }
    (offers, seconds)
}

/// Parses `BonusStore` (the Night Market).
///
/// The section is absent outside an event, so an empty result is the normal
/// answer and never an error.
pub fn parse_night_market(value: &Value) -> (Vec<RawOffer>, i64) {
    let Some(store) = value.get("BonusStore").filter(|store| store.is_object()) else {
        return (Vec::new(), 0);
    };
    let seconds = json_i64(store, "BonusStoreRemainingDurationInSeconds").unwrap_or(0);
    let Some(entries) = store.get("BonusStoreOffers").and_then(Value::as_array) else {
        return (Vec::new(), seconds);
    };
    let mut offers = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(offer) = entry.get("Offer") else {
            continue;
        };
        let Some(id) = json_str(offer, "OfferID") else {
            continue;
        };
        let base_price = vp_cost(offer.get("Cost"));
        let discounted = vp_cost(entry.get("DiscountCosts"));
        let discount = json_i64(entry, "DiscountPercent").unwrap_or(0);
        offers.push(RawOffer {
            id,
            price: if discounted > 0 {
                discounted
            } else {
                base_price
            },
            base_price,
            discount,
        });
    }
    (offers, seconds)
}

/// The featured bundle before ownership is resolved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawBundle {
    /// Bundle uuid.
    pub id: String,
    /// Summed discounted price in VP (0 when the payload carries none).
    pub price: i64,
    /// Summed pre-discount price in VP.
    pub base_price: i64,
    /// Discount percentage.
    pub discount: i64,
    /// Item ids inside the bundle, used to count what the account owns.
    pub items: Vec<String>,
    /// Seconds until the bundle leaves the store.
    pub seconds: i64,
}

/// Parses `FeaturedBundle`.
///
/// v3 carries authoritative totals (`TotalDiscountedCost`, `TotalBaseCost`,
/// `TotalDiscountPercent`) on the bundle; when they are absent the price is
/// summed from the per-item `BasePrice`/`DiscountedPrice` fields. The singular
/// `Bundle` is still present in v3; `Bundles[]` is accepted as a fallback for
/// payloads that only carry the array.
pub fn parse_bundle(value: &Value) -> Option<RawBundle> {
    let featured = value.get("FeaturedBundle")?;
    let bundle = featured.get("Bundle").or_else(|| {
        featured
            .get("Bundles")
            .and_then(Value::as_array)
            .and_then(|bundles| bundles.first())
    })?;
    let id = json_str(bundle, "DataAssetID")
        .or_else(|| json_str(bundle, "ID"))
        .filter(|id| !id.is_empty())?;
    let mut items = Vec::new();
    let mut price = 0;
    let mut base_price = 0;
    for item in bundle
        .get("Items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        price += json_i64(item, "DiscountedPrice").unwrap_or(0);
        base_price += json_i64(item, "BasePrice").unwrap_or(0);
        if let Some(item_id) = json_path(item, &["Item", "ItemID"]).and_then(Value::as_str) {
            items.push(item_id.to_ascii_lowercase());
        }
    }
    // Authoritative totals win when the payload carries them.
    let price = json_i64(bundle, "TotalDiscountedCost")
        .filter(|total| *total > 0)
        .unwrap_or(price);
    let base_price = json_i64(bundle, "TotalBaseCost")
        .filter(|total| *total > 0)
        .unwrap_or(base_price);
    let discount = json_i64(bundle, "TotalDiscountPercent")
        .or_else(|| json_i64(bundle, "DiscountPercent"))
        .unwrap_or_else(|| {
            if base_price > price && base_price > 0 {
                ((base_price - price) * 100) / base_price
            } else {
                0
            }
        });
    let seconds = json_i64(featured, "BundleRemainingDurationInSeconds")
        .or_else(|| json_i64(bundle, "DurationRemainingInSeconds"))
        .unwrap_or(0);
    Some(RawBundle {
        id,
        price,
        base_price,
        discount,
        items,
        seconds,
    })
}

/// Parses `pd /store/v1/entitlements/{puuid}` into a set of item ids.
///
/// The current payload groups entitlements by item type:
/// `EntitlementsByTypes[].Entitlements[].ItemID`. Older payloads carried a
/// flat top-level `Entitlements` array; both are accepted so an older-shaped
/// answer still resolves ownership.
pub fn parse_entitlements(value: &Value) -> HashSet<String> {
    fn collect(entries: Option<&Value>, owned: &mut HashSet<String>) {
        for entry in entries.and_then(Value::as_array).into_iter().flatten() {
            if let Some(id) = json_str(entry, "ItemID") {
                owned.insert(id.to_ascii_lowercase());
            }
        }
    }
    let mut owned = HashSet::new();
    collect(value.get("Entitlements"), &mut owned);
    if let Some(groups) = value.get("EntitlementsByTypes").and_then(Value::as_array) {
        for group in groups {
            collect(group.get("Entitlements"), &mut owned);
        }
    }
    owned
}

/// Resolves one offer into a card: name and art from the CDN, ownership from
/// the entitlement set, and the price the payload carried inline (v3 offers
/// always carry `Cost`; 0 renders as a dash, never an invented number).
pub fn resolve(offer: &RawOffer, assets: &Assets, owned: &HashSet<String>) -> StoreItem {
    let key = offer.id.to_ascii_lowercase();
    let skin = assets
        .skins
        .get(&offer.id)
        .or_else(|| assets.skins.get(&key));
    StoreItem {
        id: offer.id.clone(),
        name: skin.map(|skin| skin.name.clone()).unwrap_or_default(),
        icon: skin.map(|skin| skin.icon.clone()).unwrap_or_default(),
        price: offer.price,
        base_price: offer.base_price,
        discount: offer.discount,
        owned: owned.contains(&key),
    }
}

/// A cached storefront, tagged with the account it belongs to.
#[derive(Debug, Serialize, Deserialize)]
struct StoreFile {
    schema: u32,
    puuid: String,
    store: StoreView,
}

/// Reads the cache; `None` when it is missing, for another account, or past
/// its rotation.
pub fn load_cached(dir: &Path, puuid: &str, now: i64) -> Option<StoreView> {
    let file: StoreFile = read_json_file(&dir.join(STORE_FILE))?;
    if file.schema != SCHEMA || file.puuid != puuid {
        return None;
    }
    file.store.is_fresh(now).then_some(file.store)
}

/// Persists the storefront. Failures are logged by the caller, never fatal.
pub fn save_cached(dir: &Path, puuid: &str, store: &StoreView) -> Result<()> {
    write_json_file(
        &dir.join(STORE_FILE),
        &StoreFile {
            schema: SCHEMA,
            puuid: puuid.to_string(),
            store: store.clone(),
        },
    )
}

/// Access + entitlements tokens, mirroring [`crate::profile`].
fn build_auth(shared: &Arc<Shared>) -> Result<(RiotAuth, String)> {
    let puuid = read(&shared.snapshot).self_puuid.clone();
    let session = read(&shared.auth).session().cloned();
    let puuid = session
        .as_ref()
        .map(|session| session.puuid.clone())
        .filter(|puuid| !puuid.is_empty())
        .unwrap_or(puuid);
    if puuid.is_empty() {
        return Err(Error::NoSession);
    }
    let (access, entitlements) = {
        let auth = read(&shared.auth);
        (
            auth.tokens().access.clone(),
            auth.tokens().entitlements.clone(),
        )
    };
    if access.is_empty() || entitlements.is_empty() {
        return Err(Error::NoSession);
    }
    Ok((
        RiotAuth::new(&access, &entitlements, &shared.client_version())?,
        puuid,
    ))
}

/// Loads the storefront, from cache when the rotation is still running.
///
/// `force` skips the cache (manual refresh). Every network path costs two
/// requests — the storefront `POST` and the entitlements `GET` — and nothing
/// is fetched again until the rotation timer expires.
pub async fn load(shared: &Arc<Shared>, force: bool) -> Result<StoreView> {
    if shared.mode == "mock" {
        return crate::mock::store(shared, force);
    }
    let (auth, puuid) = build_auth(shared)?;
    let now = unix_now();
    if !force {
        if let Some(cached) = load_cached(&shared.data_dir, &puuid, now) {
            return Ok(cached);
        }
    }
    let region = shared.region();
    let storefront_path = endpoints::path::storefront(&puuid);
    let entitlements_path = endpoints::path::entitlements(&puuid);
    // v3 is a POST with an empty JSON body; a GET on the same path 404s.
    let empty_body = serde_json::json!({});
    let storefront =
        shared
            .http
            .pd_post::<Value, Value>(&region, &storefront_path, &auth, &empty_body);
    let entitlements = shared
        .http
        .pd_get::<Value>(&region, &entitlements_path, &auth);
    let (storefront, entitlements) = tokio::join!(storefront, entitlements);

    // The storefront itself is the only required payload: a missing
    // entitlement list degrades the ownership marks, never the page.
    let storefront = storefront?;
    let mut note = String::new();
    let owned = match entitlements {
        Ok(value) => parse_entitlements(&value),
        Err(err) => {
            note = format!("entitlements: {}", err.kind());
            HashSet::new()
        }
    };

    let assets = shared.assets();
    let (daily, daily_seconds) = parse_daily(&storefront);
    let (bonus, bonus_seconds) = parse_night_market(&storefront);
    let bundle = parse_bundle(&storefront);
    let view = StoreView {
        offers: daily
            .iter()
            .map(|offer| resolve(offer, &assets, &owned))
            .collect(),
        bundle_ends_at: bundle
            .as_ref()
            .filter(|bundle| bundle.seconds > 0)
            .map_or(0, |bundle| now + bundle.seconds),
        bundle: bundle.map(|bundle| {
            let key = bundle.id.to_ascii_lowercase();
            let asset = assets
                .bundles
                .get(&bundle.id)
                .or_else(|| assets.bundles.get(&key));
            BundleView {
                name: asset.map(|asset| asset.name.clone()).unwrap_or_default(),
                icon: asset.map(|asset| asset.icon.clone()).unwrap_or_default(),
                base_price: bundle.base_price,
                discount: bundle.discount,
                price: bundle.price,
                items: bundle.items.len() as i64,
                owned: bundle
                    .items
                    .iter()
                    .filter(|id| owned.contains(id.as_str()))
                    .count() as i64,
                id: bundle.id,
            }
        }),
        night_market: bonus
            .iter()
            .map(|offer| resolve(offer, &assets, &owned))
            .collect(),
        night_market_ends_at: if bonus.is_empty() || bonus_seconds <= 0 {
            0
        } else {
            now + bonus_seconds
        },
        expires_at: now + daily_seconds.max(60),
        fetched_at: now,
        owned_count: owned.len() as i64,
        note,
    };
    if let Err(err) = save_cached(&shared.data_dir, &puuid, &view) {
        eprintln!("valoradar: store cache write failed: {err}");
    }
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;

    /// A VP cost map keyed by the real currency uuid, the way Riot sends it.
    fn cost(vp: i64) -> Value {
        let mut map = serde_json::Map::new();
        map.insert(VP.to_string(), json!(vp));
        Value::Object(map)
    }

    fn assets_with_skin(level: &str, name: &str) -> Assets {
        let mut assets = Assets::default();
        assets.skins.insert(
            level.to_string(),
            crate::assets::Skin {
                level: level.to_string(),
                skin: "parent".to_string(),
                name: name.to_string(),
                icon: format!(
                    "https://media.valorant-api.com/weaponskinlevels/{level}/displayicon.png"
                ),
            },
        );
        assets
    }

    /// Captured-shape storefront: four daily offers, a bundle and no Night
    /// Market (the `BonusStore` key is simply absent outside an event).
    fn storefront_sample() -> Value {
        json!({
            "SkinsPanelLayout": {
                "SingleItemOffers": ["a", "b", "c", "d"],
                "SingleItemStoreOffers": [
                    { "OfferID": "level-vandal", "Cost": cost(1775) },
                    { "OfferID": "level-phantom", "Cost": cost(875) },
                    { "OfferID": "level-judge", "Cost": cost(1275) },
                    { "OfferID": "level-op", "Cost": cost(990) }
                ],
                "SingleItemOffersRemainingDurationInSeconds": 82800
            },
            "FeaturedBundle": {
                "Bundle": {
                    "ID": "bundle-uuid",
                    "DataAssetID": "bundle-uuid",
                    "Items": [
                        { "Item": { "ItemID": "item-1" }, "BasePrice": 2000, "DiscountedPrice": 1600 },
                        { "Item": { "ItemID": "item-2" }, "BasePrice": 1000, "DiscountedPrice": 800 }
                    ]
                },
                "Bundles": [],
                "BundleRemainingDurationInSeconds": 864000
            }
        })
    }

    #[test]
    fn daily_offers_are_ids_with_vp_costs_and_a_timer() {
        let (offers, seconds) = parse_daily(&storefront_sample());
        assert_eq!(offers.len(), 4);
        assert_eq!(offers[0].id, "level-vandal");
        assert_eq!(offers[0].price, 1775);
        assert_eq!(seconds, 82800);
    }

    #[test]
    fn an_absent_night_market_is_not_an_error() {
        let (offers, seconds) = parse_night_market(&storefront_sample());
        assert!(offers.is_empty());
        assert_eq!(seconds, 0);
    }

    #[test]
    fn an_active_night_market_carries_discounts() {
        let value = json!({
            "BonusStore": {
                "BonusStoreOffers": [
                    {
                        "Offer": { "OfferID": "level-vandal", "Cost": cost(1775) },
                        "DiscountPercent": 32,
                        "DiscountCosts": cost(1199)
                    },
                    {
                        "Offer": { "OfferID": "level-phantom", "Cost": cost(875) },
                        "DiscountPercent": 20,
                        "DiscountCosts": cost(700)
                    }
                ],
                "BonusStoreRemainingDurationInSeconds": 864000
            }
        });
        let (offers, seconds) = parse_night_market(&value);
        assert_eq!(offers.len(), 2);
        assert_eq!(offers[0].price, 1199);
        assert_eq!(offers[0].base_price, 1775);
        assert_eq!(offers[0].discount, 32);
        assert_eq!(seconds, 864000);
    }

    #[test]
    fn the_featured_bundle_sums_its_items() {
        let bundle = parse_bundle(&storefront_sample()).expect("bundle");
        assert_eq!(bundle.id, "bundle-uuid");
        assert_eq!(bundle.price, 2400);
        assert_eq!(bundle.base_price, 3000);
        assert_eq!(bundle.discount, 20);
        assert_eq!(
            bundle.items,
            vec!["item-1".to_string(), "item-2".to_string()]
        );
        assert_eq!(bundle.seconds, 864000);
    }

    #[test]
    fn a_storefront_without_a_bundle_returns_none() {
        assert!(parse_bundle(&json!({ "SkinsPanelLayout": {} })).is_none());
    }

    #[test]
    fn entitlements_lowercase_the_item_ids() {
        let owned = parse_entitlements(&json!({
            "Entitlements": [
                { "TypeID": "e7c63390", "ItemID": "LEVEL-VANDAL" },
                { "TypeID": "bcef87d6", "ItemID": "item-2" }
            ]
        }));
        assert!(owned.contains("level-vandal"));
        assert!(owned.contains("item-2"));
        assert_eq!(owned.len(), 2);
    }

    #[test]
    fn entitlements_read_the_v3_grouped_shape() {
        // Live v3 payload: entitlements grouped by item type.
        let owned = parse_entitlements(&json!({
            "EntitlementsByTypes": [
                {
                    "ItemTypeID": "t1",
                    "Entitlements": [
                        { "TypeID": "e7c63390", "ItemID": "LEVEL-VANDAL" },
                        { "TypeID": "bcef87d6", "ItemID": "item-2" }
                    ]
                },
                {
                    "ItemTypeID": "t2",
                    "Entitlements": [{ "TypeID": "e7c63390", "ItemID": "item-3" }]
                }
            ]
        }));
        assert!(owned.contains("level-vandal"));
        assert!(owned.contains("item-2"));
        assert!(owned.contains("item-3"));
        assert_eq!(owned.len(), 3);
    }

    #[test]
    fn malformed_entitlements_stay_empty() {
        assert!(parse_entitlements(&json!({ "EntitlementsByTypes": "nope" })).is_empty());
        assert!(parse_entitlements(&json!({})).is_empty());
        assert!(parse_entitlements(&json!({ "Entitlements": [ { "TypeID": "x" } ] })).is_empty());
    }

    #[test]
    fn bundle_totals_win_over_the_item_sum() {
        let mut sample = storefront_sample();
        sample["FeaturedBundle"]["Bundle"]["TotalDiscountedCost"] = json!(2200);
        sample["FeaturedBundle"]["Bundle"]["TotalBaseCost"] = json!(3000);
        sample["FeaturedBundle"]["Bundle"]["TotalDiscountPercent"] = json!(27);
        let bundle = parse_bundle(&sample).expect("bundle");
        assert_eq!(bundle.price, 2200);
        assert_eq!(bundle.base_price, 3000);
        assert_eq!(bundle.discount, 27);
    }

    #[test]
    fn a_bundle_listed_only_in_the_array_is_found() {
        // v3 payloads may carry only the Bundles array, with totals inline.
        let value = json!({
            "FeaturedBundle": {
                "Bundles": [
                    {
                        "ID": "bundle-array",
                        "DataAssetID": "bundle-array",
                        "TotalDiscountedCost": 4100,
                        "TotalBaseCost": 5000,
                        "TotalDiscountPercent": 18,
                        "DurationRemainingInSeconds": 3600,
                        "Items": [
                            { "Item": { "ItemID": "item-9" }, "BasePrice": 5000, "DiscountedPrice": 4100 }
                        ]
                    }
                ],
                "BundleRemainingDurationInSeconds": 7200
            }
        });
        let bundle = parse_bundle(&value).expect("bundle");
        assert_eq!(bundle.id, "bundle-array");
        assert_eq!(bundle.price, 4100);
        assert_eq!(bundle.base_price, 5000);
        assert_eq!(bundle.discount, 18);
        assert_eq!(bundle.seconds, 7200);
        assert_eq!(bundle.items, vec!["item-9".to_string()]);
    }

    #[test]
    fn owned_offers_are_marked_and_named_from_the_parent_skin() {
        let assets = assets_with_skin("level-vandal", "Prime Vandal");
        let owned: HashSet<String> = ["level-vandal".to_string()].into_iter().collect();
        let item = resolve(
            &RawOffer {
                id: "level-vandal".to_string(),
                price: 1775,
                ..RawOffer::default()
            },
            &assets,
            &owned,
        );
        assert_eq!(item.name, "Prime Vandal");
        assert!(item.icon.ends_with("displayicon.png"));
        assert!(item.owned);
        assert_eq!(item.price, 1775);
    }

    #[test]
    fn an_offer_the_cdn_does_not_know_stays_blank_rather_than_unknown() {
        let item = resolve(
            &RawOffer {
                id: "level-nope".to_string(),
                price: 0,
                ..RawOffer::default()
            },
            &Assets::default(),
            &HashSet::new(),
        );
        assert!(item.name.is_empty());
        assert!(item.icon.is_empty());
        assert_eq!(item.price, 0);
        assert!(!item.owned);
    }

    #[test]
    fn an_offer_without_a_cost_renders_a_dash_price() {
        // v3 carries costs inline; when one is missing the card shows the
        // muted dash instead of an invented number.
        let item = resolve(
            &RawOffer {
                id: "level-op".to_string(),
                ..RawOffer::default()
            },
            &Assets::default(),
            &HashSet::new(),
        );
        assert_eq!(item.price, 0);
    }

    #[test]
    fn the_v3_daily_shape_parses_with_inline_costs() {
        // Live v3 entries carry IsDirectPurchase/StartDate/Rewards around the
        // same OfferID + Cost block, plus sections this app does not render.
        let value = json!({
            "SkinsPanelLayout": {
                "SingleItemOffers": ["level-vandal"],
                "SingleItemStoreOffers": [
                    {
                        "OfferID": "level-vandal",
                        "Cost": cost(1775),
                        "IsDirectPurchase": true,
                        "Rewards": [{ "ItemID": "level-vandal", "ItemTypeID": "t", "Quantity": 1 }],
                        "StartDate": "2026-12-19T00:00:00Z"
                    }
                ],
                "SingleItemOffersRemainingDurationInSeconds": 3600
            },
            "AccessoryStore": {
                "AccessoryStoreOffers": [],
                "AccessoryStoreRemainingDurationInSeconds": 10
            },
            "UpgradeCurrencyStore": { "UpgradeCurrencyOffers": [] }
        });
        let (offers, seconds) = parse_daily(&value);
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].id, "level-vandal");
        assert_eq!(offers[0].price, 1775);
        assert_eq!(seconds, 3600);
    }

    #[test]
    fn the_v3_night_market_shape_parses() {
        // Live v3 entries wrap the same Offer block in BonusOfferID/IsSeen.
        let value = json!({
            "BonusStore": {
                "BonusStoreOffers": [
                    {
                        "BonusOfferID": "bonus-1",
                        "IsSeen": false,
                        "Offer": {
                            "OfferID": "level-vandal",
                            "Cost": cost(1775),
                            "IsDirectPurchase": true,
                            "Rewards": [{ "ItemID": "level-vandal", "ItemTypeID": "t", "Quantity": 1 }],
                            "StartDate": "2026-12-19T00:00:00Z"
                        },
                        "DiscountCosts": cost(1199),
                        "DiscountPercent": 32
                    }
                ],
                "BonusStoreRemainingDurationInSeconds": 1000,
                "BonusStoreSecondsSinceItStarted": 20
            }
        });
        let (offers, seconds) = parse_night_market(&value);
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].id, "level-vandal");
        assert_eq!(offers[0].price, 1199);
        assert_eq!(offers[0].base_price, 1775);
        assert_eq!(offers[0].discount, 32);
        assert_eq!(seconds, 1000);
    }

    #[test]
    fn the_cache_expires_with_the_rotation() {
        let store = StoreView {
            offers: vec![StoreItem::default()],
            expires_at: 1_000,
            ..StoreView::default()
        };
        assert!(store.is_fresh(999));
        assert!(!store.is_fresh(1_000));
        assert!(!StoreView::default().is_fresh(0));
    }

    #[test]
    fn a_storefront_without_the_panel_parses_to_nothing() {
        let (offers, seconds) = parse_daily(&json!({ "error": "nope" }));
        assert!(offers.is_empty());
        assert_eq!(seconds, 0);
    }
}
