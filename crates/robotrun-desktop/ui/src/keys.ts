// Keyboard labels for the platform the UI runs on: ⌘ and ⌥ on macOS, Ctrl
// and Alt elsewhere (a Linux keyboard has no ⌘, and its fonts often lack the
// glyph, which then comes from a fallback font and sits off-centre).

export const isMac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);

/** `"mod+K"`, `"alt+R"`, `"mod+shift+enter"` → the parts as this platform names them. */
export function keyParts(chord: string): string[] {
  return chord.split("+").map((part) => {
    switch (part.toLowerCase()) {
      case "mod":
        return isMac ? "⌘" : "Ctrl";
      case "alt":
        return isMac ? "⌥" : "Alt";
      case "shift":
        return isMac ? "⇧" : "Shift";
      case "enter":
        return "↩";
      case "esc":
        return "Esc";
      default:
        return part.length === 1 ? part.toUpperCase() : part;
    }
  });
}

/** One label for tooltips: `⌘K` on macOS, `Ctrl+K` elsewhere. */
export function keyLabel(chord: string): string {
  return keyParts(chord).join(isMac ? "" : "+");
}
