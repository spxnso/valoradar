/**
 * Profile hero: the player-card backdrop, identity and the two ratings.
 *
 * One model, built from either the own `Profile` or a `PlayerProfile`, so the
 * dashboard and every player page render the exact same hero.
 */
import { memo } from "react";
import { RankBadge } from "../components/RankBadge";
import { count, DASH, deltaLabel, percent, ratio, relativeTime } from "../lib/format";
import type { PlayerProfile, Profile } from "../lib/types";

/** Everything the hero draws, already resolved to display values. */
export interface HeroModel {
  name: string;
  tag: string;
  region: string;
  level: number | null;
  rankTier: number;
  rankName: string;
  rankIcon: string;
  rankColor: string;
  rr: number | null;
  rrDelta: number | null;
  peakName: string;
  peakTier: number;
  peakIcon: string;
  peakColor: string;
  /** Wide art: the backdrop. */
  cardWide: string;
  /** Small art: the avatar. */
  cardSmall: string;
  kd: number | null;
  hs: number | null;
  winRate: number | null;
  /** Matches the statistics were computed from. */
  sample: number;
  wins: number;
  isSelf: boolean;
  /** `riot` or `community`. */
  source: string;
  updatedAt: number;
  refreshing: boolean;
}

/** Hero model of the local player. */
export function profileHero(
  profile: Profile,
  name: string,
  region: string,
  fallbackLevel: number | null = null,
): HeroModel {
  return {
    name: name || "Not signed in",
    tag: "",
    region,
    level: profile.level ?? fallbackLevel,
    rankTier: profile.rankTier,
    rankName: profile.rankName,
    rankIcon: profile.rankIcon,
    rankColor: profile.rankColor,
    rr: profile.rr,
    rrDelta: profile.rrDelta,
    peakName: profile.peakName,
    peakTier: profile.peakTier || profile.rankTier,
    peakIcon: profile.peakIcon || profile.rankIcon,
    peakColor: profile.peakColor || profile.rankColor,
    cardWide: profile.card,
    cardSmall: profile.cardSmall,
    kd: profile.kd,
    hs: profile.hsPct,
    winRate: profile.winRate,
    sample: profile.matches.length,
    wins: profile.wins,
    isSelf: true,
    source: "riot",
    updatedAt: profile.updatedAt,
    refreshing: profile.refreshing,
  };
}

/** Hero model of any other player, whatever the source. */
export function playerHero(profile: PlayerProfile): HeroModel {
  return {
    name: profile.name || "Player",
    tag: profile.tag,
    region: profile.region,
    level: profile.level,
    rankTier: profile.rankTier,
    rankName: profile.rankName,
    rankIcon: profile.rankIcon,
    rankColor: profile.rankColor,
    rr: profile.rr,
    rrDelta: profile.rrDelta,
    peakName: profile.peakName,
    peakTier: profile.peakTier || profile.rankTier,
    peakIcon: profile.peakIcon || profile.rankIcon,
    peakColor: profile.peakColor || profile.rankColor,
    cardWide: profile.cardWide,
    cardSmall: profile.card,
    kd: profile.kd,
    hs: profile.hsPct,
    winRate: profile.winRate,
    sample: profile.sample,
    wins: profile.wins,
    isSelf: profile.isSelf,
    source: profile.source,
    updatedAt: profile.updatedAt,
    refreshing: false,
  };
}

interface HeroProps {
  model: HeroModel;
  /** Extra line under the identity, e.g. "read from the community API". */
  note?: string;
}

/** The hero itself: card art, avatar, Riot ID, current + peak rating. */
export const ProfileHero = memo(function ProfileHero({ model, note }: HeroProps) {
  const identity = model.tag ? `${model.name}#${model.tag}` : model.name;
  const unranked = model.rankTier <= 0;
  return (
    <section className="card hero hero--card">
      {model.cardWide ? (
        <img
          className="hero__art"
          src={model.cardWide}
          alt=""
          loading="lazy"
          decoding="async"
          onError={(event) => {
            event.currentTarget.style.display = "none";
          }}
        />
      ) : null}
      <div className="hero__body">
        <div className="hero__avatar">
          {model.cardSmall ? (
            <img
              src={model.cardSmall}
              alt=""
              width={64}
              height={64}
              loading="lazy"
              decoding="async"
              onError={(event) => {
                event.currentTarget.style.visibility = "hidden";
              }}
            />
          ) : (
            <span className="hero__avatar-fallback" aria-hidden="true">
              {model.name.trim().slice(0, 1).toUpperCase() || "?"}
            </span>
          )}
        </div>
        <div className="hero__identity">
          <p className="eyebrow">
            {model.region ? `${model.region.toUpperCase()} · ` : ""}
            {model.isSelf ? "YOUR PROFILE" : "PLAYER PROFILE"}
            {model.source === "community" ? " · COMMUNITY DATA" : ""}
          </p>
          <h1 className="hero__name" title={identity}>
            {identity}
          </h1>
          <p className="hero__meta">
            <span>LEVEL {count(model.level)}</span>
            <span className="dot-sep" />
            <span>{model.wins || 0} WINS THIS ACT</span>
            <span className="dot-sep" />
            <span>{model.sample} MATCHES</span>
            {model.updatedAt && !model.refreshing ? (
              <>
                <span className="dot-sep" />
                <span>UPDATED {relativeTime(model.updatedAt).toUpperCase()}</span>
              </>
            ) : null}
            {model.refreshing ? (
              <>
                <span className="dot-sep" />
                <span>REFRESHING…</span>
              </>
            ) : null}
          </p>
          {note ? <p className="hero__note">{note}</p> : null}
        </div>
        <dl className="hero__stats">
          <div>
            <dt>K/D</dt>
            <dd>{ratio(model.kd)}</dd>
          </div>
          <div>
            <dt>Headshots</dt>
            <dd>{percent(model.hs)}</dd>
          </div>
          <div>
            <dt>Win rate</dt>
            <dd>{percent(model.winRate)}</dd>
          </div>
        </dl>
      </div>

      <div className="rating">
        <div className="rating__cell">
          <span className="rating__label">Current</span>
          <RankBadge
            tier={model.rankTier}
            icon={model.rankIcon}
            color={model.rankColor}
            name={model.rankName || "Unranked"}
            size={46}
          />
          <span className="rating__main">
            <span
              className="rating__tier"
              style={{ color: unranked ? "var(--vr-muted)" : model.rankColor }}
            >
              {model.rankName || "Unranked"}
            </span>
            <span className="rating__value">
              {model.rr === null ? DASH : model.rr}
              {model.rr === null ? null : <span className="rating__unit">RR</span>}
              {model.rrDelta ? (
                <span
                  className={
                    model.rrDelta > 0 ? "rating__delta delta-up" : "rating__delta delta-down"
                  }
                >
                  {deltaLabel(model.rrDelta)}
                </span>
              ) : null}
            </span>
          </span>
        </div>
        <div className="rating__cell rating__cell--peak">
          <span className="rating__label">Peak</span>
          <RankBadge
            tier={model.peakTier}
            icon={model.peakIcon}
            color={model.peakColor}
            name={model.peakName || "Unranked"}
            size={46}
          />
          <span className="rating__main">
            <span
              className="rating__tier"
              style={{
                color: model.peakTier > 0 ? model.peakColor : "var(--vr-muted)",
              }}
            >
              {model.peakName || DASH}
            </span>
            <span className="rating__value rating__value--muted">
              {model.peakTier > 0 ? "BEST REACHED" : DASH}
            </span>
          </span>
        </div>
      </div>
    </section>
  );
});
