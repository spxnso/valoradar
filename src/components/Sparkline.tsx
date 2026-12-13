import { memo } from "react";

interface SparklineProps {
  values: number[];
  color?: string;
}

/**
 * Dependency-free RR line chart. Pure SVG sized by its container, redrawn only
 * when the profile revision changes: no timer, no layout thrash, no library.
 *
 * `preserveAspectRatio="none"` lets the path fill any card height; strokes keep
 * their hairline weight thanks to `vector-effect: non-scaling-stroke`. Colours go
 * through `style` so a CSS custom property can be passed straight in.
 */
export const Sparkline = memo(function Sparkline({
  values,
  color = "var(--vr-ink)",
}: SparklineProps) {
  if (values.length < 2) {
    return <div className="sparkline-empty">Not enough finished games yet</div>;
  }

  const width = 1000;
  const height = 300;
  const padX = 6;
  const padY = 14;
  const min = Math.min(...values);
  const max = Math.max(...values);
  const span = max - min || 1;
  const stepX = (width - padX * 2) / (values.length - 1);
  const coords = values.map((value, index) => {
    const x = padX + index * stepX;
    const y = height - padY - ((value - min) / span) * (height - padY * 2);
    return [x, y] as const;
  });
  const line = `M${coords.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(" L")}`;
  const area = `${line} L${(width - padX).toFixed(1)},${height} L${padX},${height} Z`;
  const [lastX, lastY] = coords[coords.length - 1];

  return (
    <svg
      className="sparkline"
      viewBox={`0 0 ${width} ${height}`}
      preserveAspectRatio="none"
      role="img"
      aria-label={`Ranked rating history, ${values.length} games`}
    >
      {[0.25, 0.5, 0.75].map((ratio) => (
        <line
          key={ratio}
          className="sparkline-grid"
          x1="0"
          x2={width}
          y1={height * ratio}
          y2={height * ratio}
        />
      ))}
      <path className="sparkline-area" d={area} style={{ fill: color }} />
      <path className="sparkline-line" d={line} style={{ stroke: color }} />
      <circle className="sparkline-tip" cx={lastX} cy={lastY} r="3" style={{ fill: color }} />
    </svg>
  );
});
