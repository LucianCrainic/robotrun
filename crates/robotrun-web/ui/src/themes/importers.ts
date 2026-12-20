/** Reading color schemes from the formats they are usually shared in, so a
 * scheme such as Gruvbox can be imported from whatever file is at hand:
 *
 * - a RobotRun theme (`.json`, as exported from Settings);
 * - a VS Code color theme (`.json`, comments allowed);
 * - a Base16 / Base24 scheme (`.yaml` or `.json`);
 * - a terminal scheme: Windows Terminal (`.json`), iTerm2 (`.itermcolors`),
 *   Alacritty (`.toml`/`.yml`), kitty, Ghostty, foot, WezTerm, Xresources.
 *
 * Every format comes down to a `Palette` (background, foreground and the six
 * ANSI hues, plus whatever exact UI colors the format names). */
import { contrast, isDark, normalize, parseHex, saturation } from "./color";
import { COLOR_KEYS, fromPalette, type ThemeColors, type ThemeKind } from "./themes";

export interface Imported {
  name: string;
  kind: ThemeKind;
  colors: ThemeColors;
  /** The format it was read as, e.g. "Base16 scheme". */
  format: string;
}

export function importTheme(text: string, fileName = ""): Imported {
  const fallbackName = nameFromFile(fileName);
  const json = parseJson(text);
  if (json && typeof json === "object") {
    const found = fromJson(json as Record<string, unknown>, fallbackName);
    if (found) return found;
  }
  if (/<plist[\s>]/.test(text)) return fromIterm(text, fallbackName);
  if (/^\s*base0[0-9a-f]\s*:/im.test(text)) return fromBase16(yamlPairs(text), fallbackName);
  if (/^\s*\[colors\.(primary|normal|bright)\]/m.test(text) || /^\s*(primary|normal):\s*$/m.test(text)) {
    return fromTerminal(alacritty(text), fallbackName, "Alacritty scheme");
  }
  const generic = keyValueTerminal(text);
  if (generic.bg && generic.fg && countAnsi(generic) >= 6) {
    return fromTerminal(generic, fallbackName, "terminal color scheme");
  }
  throw new Error(
    "This file is not a color scheme RobotRun reads. Use a RobotRun or VS Code theme, a Base16 scheme, " +
      "or a terminal scheme (Alacritty, kitty, Ghostty, iTerm2, Windows Terminal, WezTerm, Xresources).",
  );
}

// ---- JSON formats ----

/** JSON, or JSON with comments and trailing commas (VS Code's JSONC). */
function parseJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    /* maybe JSONC */
  }
  try {
    let out = "";
    let inString = false;
    for (let i = 0; i < text.length; i++) {
      const c = text[i];
      if (inString) {
        out += c;
        if (c === "\\") out += text[++i] ?? "";
        else if (c === '"') inString = false;
      } else if (c === '"') {
        inString = true;
        out += c;
      } else if (c === "/" && text[i + 1] === "/") {
        while (i < text.length && text[i] !== "\n") i++;
        out += "\n";
      } else if (c === "/" && text[i + 1] === "*") {
        i = text.indexOf("*/", i + 2);
        if (i < 0) break;
        i++;
      } else out += c;
    }
    return JSON.parse(out.replace(/,(\s*[}\]])/g, "$1"));
  } catch {
    return null;
  }
}

function fromJson(json: Record<string, unknown>, fallbackName: string): Imported | null {
  const str = (value: unknown) => (typeof value === "string" ? value : undefined);
  const colors = json.colors as Record<string, unknown> | undefined;

  // RobotRun's own export.
  if (colors && typeof colors === "object" && COLOR_KEYS.some((key) => key in colors) && !("editor.background" in colors)) {
    const kind: ThemeKind = json.kind === "light" ? "light" : json.kind === "dark" ? "dark" : guessKind(str(colors.surface));
    const base = fromPalette({
      kind,
      bg: str(colors.surface) ?? "",
      fg: str(colors.text) ?? "",
      red: str(colors.fail) ?? "#cf222e",
      green: str(colors.pass) ?? "#1a7f37",
      yellow: str(colors.skip) ?? "#bf8700",
      blue: str(colors.accent) ?? "#4f5bd5",
      magenta: str(colors.synHeader) ?? "#8250df",
      cyan: str(colors.synTag) ?? "#1b7c83",
      set: colors as Partial<ThemeColors>,
    });
    return { name: str(json.name) ?? fallbackName, kind, colors: base, format: "RobotRun theme" };
  }

  // VS Code color theme.
  if (colors && typeof colors === "object" && ("editor.background" in colors || "editor.foreground" in colors)) {
    return fromVsCode(json, colors as Record<string, string>, fallbackName);
  }

  // Base16 / Base24 as JSON (top level or under `palette`).
  const palette = (json.palette as Record<string, unknown> | undefined) ?? json;
  if (palette && typeof palette === "object" && "base00" in palette && "base05" in palette) {
    const pairs: Record<string, string> = {};
    for (const [key, value] of Object.entries(palette)) if (typeof value === "string") pairs[key.toLowerCase()] = value;
    for (const key of ["name", "scheme", "variant"]) if (str(json[key])) pairs[key] = str(json[key])!;
    return fromBase16(pairs, fallbackName);
  }

  // Windows Terminal: a scheme, or settings with a `schemes` list.
  const scheme = Array.isArray(json.schemes) ? (json.schemes[0] as Record<string, unknown>) : json;
  if (scheme && str(scheme.background) && str(scheme.foreground) && (str(scheme.red) || str(scheme.brightRed))) {
    const names = ["black", "red", "green", "yellow", "blue", "purple", "cyan", "white"];
    const term: Terminal = { bg: str(scheme.background), fg: str(scheme.foreground), ansi: [] };
    names.forEach((name, i) => {
      term.ansi[i] = str(scheme[name]);
      term.ansi[i + 8] = str(scheme[`bright${name[0].toUpperCase()}${name.slice(1)}`]);
    });
    term.name = str(scheme.name);
    return fromTerminal(term, fallbackName, "Windows Terminal scheme");
  }
  return null;
}

function fromVsCode(json: Record<string, unknown>, c: Record<string, string>, fallbackName: string): Imported {
  const get = (...keys: string[]) => {
    for (const key of keys) {
      const value = typeof c[key] === "string" ? normalize(c[key]) : null;
      if (value) return value;
    }
    return undefined;
  };
  const bg = get("editor.background") ?? "#1e1e1e";
  const type = typeof json.type === "string" ? json.type : "";
  const kind: ThemeKind = type.includes("light") ? "light" : type ? "dark" : guessKind(bg);
  const fg = get("editor.foreground", "foreground") ?? (kind === "dark" ? "#d4d4d4" : "#1f1f1f");
  const term: Terminal = { bg, fg, ansi: [] };
  ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"].forEach((name, i) => {
    term.ansi[i] = get(`terminal.ansi${name}`);
    term.ansi[i + 8] = get(`terminal.ansiBright${name}`);
  });
  const hue = (index: number, ...fallbacks: string[]) => pick(term, index) ?? get(...fallbacks);
  const tokens = tokenColors(json.tokenColors);
  const blue = hue(4, "textLink.foreground", "symbolIcon.functionForeground") ?? "#4f8ff7";
  const accent = [
    get("textLink.foreground"),
    get("button.background"),
    get("focusBorder"),
    get("activityBarBadge.background"),
    get("progressBar.background"),
  ].find((color) => color && saturation(color) > 0.2 && contrast(color, bg) > 2.5);
  const set: Partial<ThemeColors> = {
    canvas: differs(get("sideBar.background", "activityBar.background"), bg),
    raised: differs(get("editorWidget.background", "dropdown.background", "menu.background"), bg),
    sunken: differs(get("input.background"), bg),
    border: get("panel.border", "sideBar.border", "editorGroup.border"),
    muted: get("descriptionForeground"),
    synComment: tokens.comment,
    synKeyword: tokens.function,
    synControl: tokens.control,
    synVariable: tokens.variable,
    synTag: tokens.tag,
    synHeader: tokens.heading,
    synArgument: tokens.string,
  };
  const name = typeof json.name === "string" ? json.name : fallbackName;
  return {
    name,
    kind,
    format: "VS Code color theme",
    colors: fromPalette({
      kind,
      bg,
      fg,
      red: hue(1, "errorForeground", "editorError.foreground") ?? "#f14c4c",
      green: hue(2, "gitDecoration.addedResourceForeground", "terminal.ansiGreen") ?? "#3fb950",
      yellow: hue(3, "editorWarning.foreground") ?? "#d29922",
      blue,
      magenta: hue(5) ?? "#c586c0",
      cyan: hue(6) ?? "#4ec9b0",
      accent,
      set: defined(set),
    }),
  };
}

/** Colors of a few scopes from VS Code `tokenColors`. */
function tokenColors(list: unknown) {
  const found: Record<string, string | undefined> = {};
  if (!Array.isArray(list)) return found;
  const want: [string, RegExp][] = [
    ["comment", /^comment/],
    ["function", /^(entity\.name\.function|support\.function)/],
    ["control", /^keyword\.control/],
    ["variable", /^variable(\.other)?$|^variable\.parameter/],
    ["tag", /^entity\.name\.tag/],
    ["heading", /^(markup\.heading|entity\.name\.section)/],
    ["string", /^string$|^string\.quoted/],
  ];
  for (const rule of list as { scope?: string | string[]; settings?: { foreground?: string } }[]) {
    const color = rule?.settings?.foreground && normalize(rule.settings.foreground);
    if (!color) continue;
    const scopes = Array.isArray(rule.scope) ? rule.scope : (rule.scope ?? "").split(",");
    for (const scope of scopes.map((s) => s.trim())) {
      for (const [key, pattern] of want) if (!found[key] && pattern.test(scope)) found[key] = color;
    }
  }
  return found;
}

// ---- Base16 ----

/** `key: value` lines of a flat or nested YAML file (enough for Base16). */
function yamlPairs(text: string): Record<string, string> {
  const pairs: Record<string, string> = {};
  for (const line of text.split(/\r?\n/)) {
    const match = /^\s*([A-Za-z0-9_-]+)\s*:\s*(?:"([^"]*)"|'([^']*)'|([^#\n]*?))\s*(?:#.*)?$/.exec(line);
    const value = match && (match[2] ?? match[3] ?? match[4] ?? "").trim();
    if (match && value) pairs[match[1].toLowerCase()] = value;
  }
  return pairs;
}

function fromBase16(b: Record<string, string>, fallbackName: string): Imported {
  const color = (key: string) => normalize(b[key] ?? "") ?? undefined;
  const bg = color("base00");
  const fg = color("base05");
  if (!bg || !fg) throw new Error("This Base16 scheme has no base00 or base05 color.");
  const kind: ThemeKind = b.variant === "light" ? "light" : b.variant === "dark" ? "dark" : guessKind(bg);
  return {
    name: b.name || b.scheme || fallbackName,
    kind,
    format: "Base16 scheme",
    colors: fromPalette({
      kind,
      bg,
      fg,
      red: color("base08") ?? "#cc241d",
      orange: color("base09"),
      yellow: color("base0a") ?? "#d79921",
      green: color("base0b") ?? "#98971a",
      cyan: color("base0c") ?? "#689d6a",
      blue: color("base0d") ?? "#458588",
      magenta: color("base0e") ?? "#b16286",
      set: defined({
        border: color("base01"),
        borderStrong: color("base02"),
        idle: color("base02"),
        synComment: color("base03"),
        muted: color("base04"),
      }),
    }),
  };
}

// ---- terminal schemes ----

interface Terminal {
  bg?: string;
  fg?: string;
  /** ANSI 0–15; bright colors are 8–15. */
  ansi: (string | undefined)[];
  name?: string;
}

const countAnsi = (term: Terminal) => term.ansi.filter(Boolean).length;

/** Of an ANSI color and its bright twin, the one that is a real hue and reads
 * best on the background (bright is lighter in dark schemes, darker in some
 * light ones, and not a hue at all in Solarized). */
function pick(term: Terminal, index: number): string | undefined {
  const bg = term.bg ?? "#000000";
  // Solarized-style schemes put greys in most bright slots: use none of them.
  const greyBrights = [9, 10, 11, 12, 13, 14].filter((i) => {
    const c = term.ansi[i] && normalize(term.ansi[i]!);
    return c && saturation(c) < 0.12;
  }).length;
  const options = [term.ansi[index], greyBrights >= 3 ? undefined : term.ansi[index + 8]]
    .map((c) => (c ? normalize(c) : null))
    .filter((c): c is string => !!c);
  const hues = options.filter((c) => saturation(c) > 0.08);
  const pool = hues.length ? hues : options;
  return pool.sort((a, b) => contrast(b, bg) - contrast(a, bg))[0];
}

function fromTerminal(term: Terminal, fallbackName: string, format: string): Imported {
  const bg = term.bg && normalize(term.bg);
  const fg = term.fg && normalize(term.fg);
  if (!bg || !fg) throw new Error(`This ${format} has no background or foreground color.`);
  const kind = guessKind(bg);
  const grey = term.ansi[8] && normalize(term.ansi[8]);
  return {
    name: term.name || fallbackName,
    kind,
    format,
    colors: fromPalette({
      kind,
      bg,
      fg,
      red: pick(term, 1) ?? "#cc241d",
      green: pick(term, 2) ?? "#98971a",
      yellow: pick(term, 3) ?? "#d79921",
      blue: pick(term, 4) ?? "#458588",
      magenta: pick(term, 5) ?? "#b16286",
      cyan: pick(term, 6) ?? "#689d6a",
      // Bright black is usually the comment grey (not in Solarized, where it
      // is a background tone).
      set: grey && contrast(grey, bg) >= 2.2 && saturation(grey) < 0.25 ? { subtle: grey } : {},
    }),
  };
}

const ANSI_NAMES = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];

/** Alacritty, TOML (`[colors.normal]`) or the older YAML. */
function alacritty(text: string): Terminal {
  const term: Terminal = { ansi: [] };
  let section = "";
  for (const line of text.split(/\r?\n/)) {
    const header = /^\s*\[colors\.(\w+)\]/.exec(line) ?? /^\s*(primary|normal|bright|dim|cursor|selection):\s*$/.exec(line);
    if (header) {
      section = header[1];
      continue;
    }
    if (/^\s*\[/.test(line)) section = "";
    const pair = /^\s*(\w+)\s*[:=]\s*["']?(?:#|0x)([0-9a-f]{6})["']?/i.exec(line);
    if (!pair) continue;
    const [, key, hex] = pair;
    if (section === "primary" && key === "background") term.bg = `#${hex}`;
    else if (section === "primary" && key === "foreground") term.fg = `#${hex}`;
    else if (section === "normal" || section === "bright") {
      const index = ANSI_NAMES.indexOf(key);
      if (index >= 0) term.ansi[index + (section === "bright" ? 8 : 0)] = `#${hex}`;
    }
  }
  return term;
}

/** kitty, Ghostty, foot, WezTerm, Xresources and similar `key value` files. */
function keyValueTerminal(text: string): Terminal {
  const term: Terminal = { ansi: [] };
  const hex = String.raw`["']?(?:#|0x)?([0-9a-f]{6})\b`;
  for (const line of text.split(/\r?\n/)) {
    if (/^\s*(#|!|;|\/\/)/.test(line)) continue;
    let m = new RegExp(String.raw`^\s*palette\s*=\s*(\d{1,2})\s*=\s*${hex}`, "i").exec(line);
    if (m) {
      term.ansi[Number(m[1])] = `#${m[2]}`;
      continue;
    }
    m = new RegExp(String.raw`^\s*(?:[\w*]*[.*])?(color(\d{1,2})|regular(\d)|bright(\d)|background|foreground)\s*[:=]?\s*${hex}`, "i").exec(line);
    if (m) {
      const [, key, color, regular, bright, value] = m;
      const v = `#${value}`;
      if (color !== undefined) term.ansi[Number(color)] = v;
      else if (regular !== undefined) term.ansi[Number(regular)] = v;
      else if (bright !== undefined) term.ansi[Number(bright) + 8] = v;
      else if (key.toLowerCase() === "background") term.bg = v;
      else term.fg = v;
      continue;
    }
    // WezTerm: ansi = ["#…", …] and brights = [...]
    const list = /^\s*(ansi|brights)\s*=\s*\[(.*)\]/i.exec(line);
    if (list) {
      const colors = [...list[2].matchAll(/#([0-9a-f]{6})/gi)].map((c) => `#${c[1]}`);
      colors.forEach((c, i) => (term.ansi[i + (list[1].toLowerCase() === "brights" ? 8 : 0)] = c));
    }
  }
  return term;
}

/** iTerm2 `.itermcolors`: a plist of `{Red,Green,Blue} Component` reals. */
function fromIterm(text: string, fallbackName: string): Imported {
  const doc = new DOMParser().parseFromString(text, "application/xml");
  const root = doc.querySelector("plist > dict");
  if (!root) throw new Error("This iTerm2 color file has no color list.");
  const colors: Record<string, string> = {};
  const children = Array.from(root.children);
  for (let i = 0; i < children.length - 1; i++) {
    if (children[i].tagName !== "key" || children[i + 1].tagName !== "dict") continue;
    const entry = Array.from(children[i + 1].children);
    const component = (name: string) => {
      const index = entry.findIndex((e) => e.tagName === "key" && e.textContent === `${name} Component`);
      return index >= 0 ? Number(entry[index + 1]?.textContent ?? 0) : 0;
    };
    const rgb = ["Red", "Green", "Blue"].map((n) => Math.round(component(n) * 255));
    colors[children[i].textContent ?? ""] = `#${rgb.map((n) => n.toString(16).padStart(2, "0")).join("")}`;
  }
  const term: Terminal = { bg: colors["Background Color"], fg: colors["Foreground Color"], ansi: [] };
  for (let i = 0; i < 16; i++) term.ansi[i] = colors[`Ansi ${i} Color`];
  return fromTerminal(term, fallbackName, "iTerm2 color scheme");
}

// ---- helpers ----

function guessKind(bg: string | undefined): ThemeKind {
  return bg && parseHex(bg) && !isDark(bg) ? "light" : "dark";
}

function differs(color: string | undefined, bg: string) {
  return color && color !== bg ? color : undefined;
}

function defined<T extends object>(object: T): Partial<T> {
  return Object.fromEntries(Object.entries(object).filter(([, v]) => v !== undefined)) as Partial<T>;
}

function nameFromFile(fileName: string) {
  const base = fileName.replace(/^.*[\\/]/, "").replace(/\.[^.]+$/, "").replace(/[-_.]+/g, " ").trim();
  if (!base) return "Imported theme";
  return base.replace(/\b\w/g, (c) => c.toUpperCase());
}
