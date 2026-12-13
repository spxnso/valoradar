/// <reference types="vite/client" />

/**
 * Build-time variables used only by the screenshot harness (`pnpm --mock`
 * runs, never a release build). They are inlined by Vite, so an unset variable
 * disappears from the bundle.
 */
interface ImportMetaEnv {
  /** Opens the dashboard on `overview`, `matches`, `live` or `settings`. */
  readonly VITE_MOCK_TAB?: string;
  /** Opens a player page instead of a tab (mock PUUID). */
  readonly VITE_MOCK_PLAYER?: string;
}

interface ImportMeta {
  readonly env: ImportMetaEnv;
}
