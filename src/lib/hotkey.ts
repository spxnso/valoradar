/**
 * Scoreboard-key names, shared with `src-tauri/src/hotkey.rs`.
 *
 * `KeyboardEvent.code` is used rather than `.key`: the setting binds a physical
 * key, so it keeps working on non-US layouts (the Rust hook sees the same
 * physical key). The returned names are exactly the ones `hotkey::BINDINGS`
 * accepts; anything else is reported as unsupported.
 */

const NAMES: Record<string, string> = {
  Tab: "Tab",
  CapsLock: "CapsLock",
  Space: "Space",
  Escape: "Escape",
  Backquote: "Backquote",
  Minus: "Minus",
  Equal: "Equal",
  BracketLeft: "BracketLeft",
  BracketRight: "BracketRight",
  Backslash: "Backslash",
  IntlBackslash: "Backslash",
  Semicolon: "Semicolon",
  Quote: "Quote",
  Comma: "Comma",
  Period: "Period",
  Slash: "Slash",
  Enter: "Enter",
  NumpadEnter: "Enter",
  Backspace: "Backspace",
  Delete: "Delete",
  Insert: "Insert",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  ArrowLeft: "ArrowLeft",
  ArrowRight: "ArrowRight",
  ArrowUp: "ArrowUp",
  ArrowDown: "ArrowDown",
  ShiftLeft: "Shift",
  ShiftRight: "Shift",
  ControlLeft: "Control",
  ControlRight: "Control",
  AltLeft: "Alt",
  AltRight: "Alt",
  MetaLeft: "Meta",
  MetaRight: "Meta",
};

/** `KeyA` -> `A`, `Digit4` -> `4`, or `null` when the key cannot be bound. */
export function hotkeyName(code: string): string | null {
  if (code in NAMES) return NAMES[code];
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-2])$/.test(code)) return code;
  return null;
}

/** Human label for the settings screen. */
export function hotkeyLabel(name: string): string {
  switch (name) {
    case "Space":
      return "Space";
    case "Backquote":
      return "`";
    case "Minus":
      return "-";
    case "Equal":
      return "=";
    case "BracketLeft":
      return "[";
    case "BracketRight":
      return "]";
    case "Backslash":
      return "\\";
    case "Semicolon":
      return ";";
    case "Quote":
      return "'";
    case "Comma":
      return ",";
    case "Period":
      return ".";
    case "Slash":
      return "/";
    case "ArrowLeft":
      return "←";
    case "ArrowRight":
      return "→";
    case "ArrowUp":
      return "↑";
    case "ArrowDown":
      return "↓";
    default:
      return name;
  }
}
