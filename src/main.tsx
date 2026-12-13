import { StrictMode } from "react";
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
