import { StrictMode } from "react";
// One font package, latin subset only: Barlow Condensed is the free stand-in
// for VALORANT's Tungsten/DIN Next (see design-tokens.css).
import "@fontsource/barlow-condensed/latin-400.css";
import "@fontsource/barlow-condensed/latin-600.css";
import "@fontsource/barlow-condensed/latin-700.css";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { initStores } from "./lib/store";
import "./styles.css";

const container = document.getElementById("root");
if (container) {
  createRoot(container).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
  // Subscribe to backend events and pull the initial snapshot. Failures are
  // non-fatal: the UI simply renders the empty state.
  void initStores().catch((error: unknown) => {
    console.error("valoradar: init failed", error);
  });
}
