import { memo } from "react";
import { initials } from "../lib/format";

interface AgentIconProps {
  icon: string;
  name: string;
  size?: number;
}

/**
 * Agent portrait with a text fallback. Images are lazy and decoded off the main
 * thread; a broken URL keeps the initial visible instead of an empty box.
 */
export const AgentIcon = memo(function AgentIcon({
  icon,
  name,
  size = 30,
}: AgentIconProps) {
  return (
    <span className="agent-icon" style={{ width: size, height: size }}>
      <span className="agent-initial">{initials(name)}</span>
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
      ) : null}
    </span>
  );
});
