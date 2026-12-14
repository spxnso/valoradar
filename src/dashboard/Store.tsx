/**
 * Store page: the four daily offers, the featured bundle and the Night Market.
 *
 * Data is fetched once on mount and cached in Rust until Riot's own rotation
 * timer runs out, so switching tabs inside a rotation costs zero requests. The
 * only timer in the page is the countdown, which lives in its own memoized
 * component: the cards never re-render when a second ticks over.
 */
import { memo, useCallback, useEffect, useState, type ReactNode } from "react";
import { getStore } from "../lib/api";
import { DASH } from "../lib/format";
import type { StoreBundle, StoreItem, StoreView } from "../lib/types";
import { EmptyState } from "./panels";

type Status = "loading" | "ready" | "error";

interface StorePageProps {
  /** Opens Settings, used by the "start VALORANT" hint. */
  onOpenSettings?: () => void;
}

export const StorePage = memo(function StorePage({ onOpenSettings }: StorePageProps) {
  const [status, setStatus] = useState<Status>("loading");
  const [data, setData] = useState<StoreView | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const load = useCallback((force: boolean) => {
    setBusy(true);
    getStore(force)
      .then((next) => {
        setData(next);
        setStatus("ready");
        setError("");
      })
      .catch((reason: unknown) => {
        setStatus("error");
        setError(typeof reason === "string" ? reason : "unavailable");
      })
      .finally(() => setBusy(false));
  }, []);

  useEffect(() => {
    load(false);
  }, [load]);

  if (status === "loading") {
    return (
      <div className="store">
        <StoreHeader />
        <section className="card">
          <div className="store__skeleton">
            <span className="skeleton skeleton--block" />
            <span className="skeleton skeleton--block" />
          </div>
        </section>
      </div>
    );
  }

  if (status === "error" || !data) {
    return (
      <div className="store">
        <StoreHeader />
        <section className="card store__state">
          <EmptyState
            title={error === "no-session" ? "Start VALORANT to load your store" : "Store unavailable"}
            detail={
              error === "no-session"
                ? "Riot only serves the storefront to the game client, so it needs the game running and signed in. Nothing here is fetched in the meantime."
                : "Riot did not answer the storefront request. Starting the game and refreshing usually fixes it."
            }
          />
          <div className="store__state-actions">
            <button className="button ghost" onClick={() => load(true)} disabled={busy}>
              {busy ? "Loading…" : "Try again"}
            </button>
            <span className="store__hint">
              Signed in elsewhere? The region lives in
              <button className="link" onClick={onOpenSettings}>
                settings
              </button>
              .
            </span>
          </div>
        </section>
      </div>
    );
  }

  const bundle = data.bundle;
  return (
    <div className="store">
      <StoreHeader
        sub={`Read from Riot's storefront · ${data.ownedCount} items owned · Valoradar never buys anything`}
        actions={
          <>
            <div className="store__timer">
              <span className="store__label">Rotates in</span>
              <Countdown endsAt={data.expiresAt} />
            </div>
            <button
              className="button ghost"
              onClick={() => load(true)}
              disabled={busy}
              title="Re-read the storefront from Riot"
            >
              {busy ? "Refreshing…" : "Refresh"}
            </button>
          </>
        }
      />

      <div className="store__grid">
        {data.offers.map((offer) => (
          <OfferCard key={offer.id || offer.name} item={offer} />
        ))}
      </div>

      {bundle ? <BundleCard bundle={bundle} endsAt={data.bundleEndsAt} /> : null}

      {data.nightMarket.length > 0 ? (
        <section className="store__night">
          <div className="store__night-head">
            <h2 className="store__night-title">Night Market</h2>
            <span className="store__night-sub">
              Limited-time discounts · closes in <Countdown endsAt={data.nightMarketEndsAt} />
            </span>
          </div>
          <div className="store__grid store__grid--night">
            {data.nightMarket.map((offer, index) => (
              <OfferCard key={offer.id || `${offer.name}-${index}`} item={offer} night />
            ))}
          </div>
        </section>
      ) : null}

      <p className="store__foot">
        Prices come from the game client. Offers change daily at 00:00 UTC; the Night Market only
        exists during Riot&apos;s events.
      </p>
    </div>
  );
});

/** Page title plus an optional right-hand action cluster. */
const StoreHeader = memo(function StoreHeader({
  sub,
  actions,
}: {
  sub?: string;
  actions?: ReactNode;
}) {
  return (
    <div className="store__head">
      <div>
        <h1 className="store__title">Store</h1>
        <p className="store__sub">
          {sub ?? "Daily offers, the featured bundle and the Night Market"}
        </p>
      </div>
      {actions ? <div className="store__head-side">{actions}</div> : null}
    </div>
  );
});

/** One offer card: art, name, price, discount and the owned marker. */
const OfferCard = memo(function OfferCard({
  item,
  night = false,
}: {
  item: StoreItem;
  night?: boolean;
}) {
  return (
    <article className={night ? "store-card store-card--night" : "store-card"}>
      <div className="store-card__art">
        {item.icon ? (
          <img
            className="store-card__img"
            src={item.icon}
            alt=""
            loading="lazy"
            decoding="async"
            onError={(event) => {
              event.currentTarget.style.visibility = "hidden";
            }}
          />
        ) : (
          <span className="store-card__img store-card__img--empty" aria-hidden="true" />
        )}
        {item.discount > 0 ? (
          <span className="store-card__discount">-{item.discount}%</span>
        ) : null}
      </div>
      <div className="store-card__body">
        <span className={item.name ? "store-card__name" : "store-card__name store-card__name--empty"}>
          {item.name || DASH}
        </span>
        {item.owned ? (
          // The game replaces the price with the owned state, not an extra badge.
          <span className="store-card__owned">Owned</span>
        ) : (
          <span className="store-card__prices">
            {item.basePrice > 0 && item.basePrice > item.price ? (
              <span className="store-card__was">{withVp(item.basePrice)}</span>
            ) : null}
            <span className="store-card__price">{price(item.price)}</span>
          </span>
        )}
      </div>
    </article>
  );
});

/** The featured bundle: one wide card instead of a fourth column. */
const BundleCard = memo(function BundleCard({
  bundle,
  endsAt,
}: {
  bundle: StoreBundle;
  endsAt: number;
}) {
  return (
    <section className="store-bundle">
      <div className="store-bundle__art">
        {bundle.icon ? (
          <img
            className="store-bundle__img"
            src={bundle.icon}
            alt=""
            loading="lazy"
            decoding="async"
            onError={(event) => {
              event.currentTarget.style.visibility = "hidden";
            }}
          />
        ) : null}
      </div>
      <div className="store-bundle__body">
        <span className="store__label">Featured bundle</span>
        <h2 className={bundle.name ? "store-bundle__name" : "store-bundle__name is-empty"}>
          {bundle.name || DASH}
        </h2>
        <p className="store-bundle__meta">
          {bundle.items} items
          {bundle.owned > 0 ? ` · ${bundle.owned} owned` : ""}
          {bundle.discount > 0 ? ` · ${bundle.discount}% off` : ""}
          {endsAt > 0 ? (
            <>
              {" · closes in "}
              <Countdown endsAt={endsAt} />
            </>
          ) : null}
        </p>
      </div>
      <div className="store-bundle__price">
        {bundle.basePrice > bundle.price && bundle.basePrice > 0 ? (
          <span className="store-card__was">{withVp(bundle.basePrice)}</span>
        ) : null}
        <span className="store-bundle__amount">{price(bundle.price)}</span>
      </div>
    </section>
  );
});

/**
 * Countdown to a unix timestamp.
 *
 * Its own component so the tick only re-renders this line: the cards above stay
 * untouched for as long as the page is open. No timer is created when the
 * timestamp is missing, and the tick is skipped while the window is hidden.
 */
const Countdown = memo(function Countdown({ endsAt }: { endsAt: number }) {
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    if (!endsAt) return;
    const handle = setInterval(() => {
      if (!document.hidden) setNow(Date.now());
    }, 1000);
    return () => clearInterval(handle);
  }, [endsAt]);

  if (!endsAt) return <span className="store__clock">{DASH}</span>;
  const seconds = Math.max(0, endsAt - Math.floor(now / 1000));
  return <span className="store__clock">{duration(seconds)}</span>;
});

/** `2D 12H` above a day, `04H 12M` below, tabular so it never jitters. */
export function duration(seconds: number): string {
  if (seconds <= 0) return "0H 00M";
  const days = Math.floor(seconds / 86_400);
  const hours = Math.floor((seconds % 86_400) / 3_600);
  const minutes = Math.floor((seconds % 3_600) / 60);
  if (days > 0) return `${days}D ${String(hours).padStart(2, "0")}H`;
  return `${String(hours).padStart(2, "0")}H ${String(minutes).padStart(2, "0")}M`;
}

function price(vp: number): string {
  return vp > 0 ? withVp(vp) : DASH;
}

function withVp(vp: number): string {
  return `${vp.toLocaleString("en-US")} VP`;
}
