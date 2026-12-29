/**
 * Parses and matches desktop keyboard shortcuts like "Ctrl+Shift+S", "Ctrl+Tab", "Ctrl+,".
 * Treats Meta (Cmd on macOS) interchangeably with Ctrl so shortcuts work cross-platform.
 */

export function normalizeKeyName(key: string): string {
  if (key === " ") return "Space";
  if (key.length === 1) return key.toUpperCase();
  const map: Record<string, string> = {
    ArrowUp: "Up",
    ArrowDown: "Down",
    ArrowLeft: "Left",
    ArrowRight: "Right",
    Escape: "Esc",
  };
  return map[key] ?? key;
}

export function formatKeyboardEvent(e: KeyboardEvent): string | null {
  const ignored = ["Control", "Shift", "Alt", "Meta"];
  if (ignored.includes(e.key)) return null;

  const parts: string[] = [];
  if (e.ctrlKey || e.metaKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  parts.push(normalizeKeyName(e.key));
  return parts.join("+");
}

export function matchesShortcut(e: KeyboardEvent, combo: string): boolean {
  if (!combo) return false;
  const tokens = combo
    .split("+")
    .map((t) => t.trim())
    .filter(Boolean);
  if (tokens.length === 0) return false;

  const wantCtrl = tokens.some(
    (t) => t.toLowerCase() === "ctrl" || t.toLowerCase() === "cmd",
  );
  const wantShift = tokens.some((t) => t.toLowerCase() === "shift");
  const wantAlt = tokens.some((t) => t.toLowerCase() === "alt");
  const mainKey = tokens[tokens.length - 1];

  const hasCtrl = e.ctrlKey || e.metaKey;
  if (hasCtrl !== wantCtrl) return false;
  if (e.shiftKey !== wantShift) return false;
  if (e.altKey !== wantAlt) return false;

  return normalizeKeyName(e.key).toLowerCase() === mainKey.toLowerCase();
}
