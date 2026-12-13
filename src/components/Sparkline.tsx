import { memo } from "react";

interface SparklineProps {
  values: number[];
  height?: number;
  color?: string;
}

/**
 * Dependency-free RR sparkline. Rendered once per profile refresh, not on a
 * timer, and pure SVG so there is no layout thrash.
 */
export const Sparkline = memo(function Sparkline({
  values,
  height = 120,
  color = "#56d6d6",
}: SparklineProps) {
  if (values.length < 2) {
    return (
      <div className="sparkline-empty" style={{ height }}>
        Not enough finished games yet
      </div>
    );
  }
  const width = 560;
  const padding = 10;
  const min = Math.min(...values);
  const max = Math.max(...values);
  const span = max - min || 1;
  const stepX = (width - padding * 2) / (values.length - 1);
  const points = values.map((value, index) => {
    const x = padding + index * stepX;
    const y = height - padding - ((value - min) / span) * (height - padding * 2);
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });
  const line = `M${points.join(" L")}`;
  const area = `${line} L${(width - padding).toFixed(1)},${height - padding} L${padding},${height - padding} Z`;

  return (
    <svg
      className="sparkline"
      viewBox={`0 0 ${width} ${height}`}
      preserveAspectRatio="none"
      role="img"
      aria-label={`Ranked rating history, ${values.length} games`}
    >
      <path d={area} fill={color} opacity="0.12" />
      <path d={line} fill="none" stroke={color} strokeWidth="2" strokeLinejoin="round" />
      <text x={padding} y={12} className="sparkline-label">
        {max}
      </text>
      <text x={padding} y={height - 2} className="sparkline-label">
        {min}
      </text>
    </svg>
  );
});
