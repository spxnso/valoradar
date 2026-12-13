import { memo } from "react";

interface RankBadgeProps {
  tier: number;
  icon: string;
  color: string;
  name: string;
  size?: number;
}

/**
 * Rank badge. Falls back to a coloured diamond with the tier number when the
 * asset cache has no badge URL (offline first run).
 */
export const RankBadge = memo(function RankBadge({
  tier,
  icon,
  color,
  name,
  size = 20,
}: RankBadgeProps) {
  if (tier === 0) {
    return <span className="rank-badge rank-badge-empty" title="Unranked" />;
  }
  return (
    <span className="rank-badge" title={name} style={{ width: size, height: size }}>
      {icon ? (
        <img
          src={icon}
          alt={name}
          width={size}
          height={size}
          loading="lazy"
          decoding="async"
          draggable={false}
          onError={(event) => {
            event.currentTarget.style.visibility = "hidden";
          }}
        />
      ) : (
        <span className="rank-fallback" style={{ background: color }}>
          {tier}
        </span>
      )}
    </span>
  );
});
