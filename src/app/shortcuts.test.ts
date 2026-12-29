import { describe, expect, it } from "vitest";
import { formatKeyboardEvent, matchesShortcut } from "./shortcuts";

describe("Keyboard Shortcut Matcher", () => {
  it("matches Ctrl and Meta combinations identically across platforms", () => {
    const winEvent = new KeyboardEvent("keydown", { key: "s", ctrlKey: true });
    const macEvent = new KeyboardEvent("keydown", { key: "s", metaKey: true });
    const shiftEvent = new KeyboardEvent("keydown", {
      key: "S",
      ctrlKey: true,
      shiftKey: true,
    });

    expect(matchesShortcut(winEvent, "Ctrl+S")).toBe(true);
    expect(matchesShortcut(macEvent, "Ctrl+S")).toBe(true);
    expect(matchesShortcut(shiftEvent, "Ctrl+S")).toBe(false);
    expect(matchesShortcut(shiftEvent, "Ctrl+Shift+S")).toBe(true);
  });

  it("formats keyboard events into normalized shortcut labels", () => {
    const e = new KeyboardEvent("keydown", {
      key: ",",
      ctrlKey: true,
    });
    expect(formatKeyboardEvent(e)).toBe("Ctrl+,");

    const modifierOnly = new KeyboardEvent("keydown", {
      key: "Control",
      ctrlKey: true,
    });
    expect(formatKeyboardEvent(modifierOnly)).toBeNull();
  });
});
