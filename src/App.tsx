import { Dashboard } from "./dashboard/Dashboard";
import { Overlay } from "./overlay/Overlay";

/**
 * Two windows, one bundle. The overlay window is created with
 * `index.html#/overlay`; everything else renders the dashboard.
 */
function isOverlayRoute(): boolean {
  const hash = window.location.hash.replace(/^#/, "");
  const path = window.location.pathname.replace(/\/+$/, "");
  return hash === "/overlay" || path.endsWith("/overlay");
}

export function App() {
  return isOverlayRoute() ? <Overlay /> : <Dashboard />;
}
