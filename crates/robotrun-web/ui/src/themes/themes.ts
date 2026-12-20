/** Color themes: the editable colors of a theme, the CSS tokens derived from
 * them, and the themes RobotRun ships with.
 *
 * A theme names 24 colors (surfaces, text, accent, test statuses and source
 * highlighting); the translucent tokens (`--pass-soft`, `--hover`, …) are
 * derived, so a custom theme never has to spell them out. */
import { alpha, contrast, mix, normalize, readable } from "./color";

export type ThemeKind = "dark" | "light";

export const COLOR_KEYS = [
  "canvas",
  "surface",
  "raised",
  "sunken",
  "border",
  "borderStrong",
  "text",
  "muted",
  "subtle",
  "accent",
  "onAccent",
  "pass",
  "fail",
  "skip",
  "idle",
  "synHeader",
  "synSetting",
  "synName",
  "synKeyword",
  "synArgument",
  "synVariable",
  "synComment",
  "synControl",
  "synTag",
] as const;
export type ColorKey = (typeof COLOR_KEYS)[number];
export type ThemeColors = Record<ColorKey, string>;

export interface Theme {
  id: string;
  name: string;
  kind: ThemeKind;
  colors: ThemeColors;
  /** Shipped with RobotRun: cannot be edited or deleted, only duplicated. */
  builtin?: boolean;
}

/** How the editor groups and names the colors. */
export const COLOR_GROUPS: { title: string; keys: [ColorKey, string, string][] }[] = [
  {
    title: "Surfaces",
    keys: [
      ["canvas", "Canvas", "Behind the panels"],
      ["surface", "Surface", "Panels and bars"],
      ["raised", "Raised", "Cards, menus, sheets"],
      ["sunken", "Sunken", "Fields and tracks"],
      ["border", "Border", "Dividers"],
      ["borderStrong", "Strong border", "Controls"],
    ],
  },
  {
    title: "Text",
    keys: [
      ["text", "Text", "Body text"],
      ["muted", "Muted", "Secondary text"],
      ["subtle", "Subtle", "Hints and placeholders"],
      ["accent", "Accent", "Selection, focus, running"],
      ["onAccent", "On accent", "Text on accent fills"],
    ],
  },
  {
    title: "Test status",
    keys: [
      ["pass", "Passed", ""],
      ["fail", "Failed", ""],
      ["skip", "Skipped", ""],
      ["idle", "Not run", ""],
    ],
  },
  {
    title: "Source highlighting",
    keys: [
      ["synHeader", "Section headers", "*** Test Cases ***"],
      ["synSetting", "Settings", "[Tags], Library"],
      ["synName", "Test names", ""],
      ["synKeyword", "Keywords", "Log, Should Be Equal"],
      ["synArgument", "Arguments", ""],
      ["synVariable", "Variables", "${name}"],
      ["synComment", "Comments", "# …"],
      ["synControl", "Control", "IF, FOR, END"],
      ["synTag", "Tags", ""],
    ],
  },
];

/** `borderStrong` → `--border-strong`. */
export const cssVar = (key: string) => `--${key.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`;

/** Every CSS custom property a theme sets. */
export function tokens(theme: Theme): Record<string, string> {
  const c = theme.colors;
  const dark = theme.kind === "dark";
  const soft = dark ? 0.18 : 0.12;
  const out: Record<string, string> = {};
  for (const key of COLOR_KEYS) out[cssVar(key)] = c[key];
  Object.assign(out, {
    "--accent-soft": alpha(c.accent, dark ? 0.16 : 0.12),
    "--hover": alpha(c.text, 0.05),
    "--pass-soft": alpha(c.pass, soft),
    "--fail-soft": alpha(c.fail, soft),
    "--skip-soft": alpha(c.skip, soft),
    "--running-soft": alpha(c.accent, soft),
    "--idle-soft": alpha(c.idle, 0.35),
    "--shadow": dark ? "rgb(0 0 0 / 0.45)" : alpha(c.text, 0.1),
    "--scrim": dark ? "rgb(0 0 0 / 0.55)" : "rgb(0 0 0 / 0.28)",
    "--selection": alpha(c.accent, 0.28),
    "--scroll-thumb": alpha(c.muted, 0.35),
    "--scroll-thumb-hover": alpha(c.muted, 0.55),
  });
  return out;
}

/** The few colors every scheme has; the rest of a theme is derived. */
export interface Palette {
  kind: ThemeKind;
  bg: string;
  fg: string;
  red: string;
  green: string;
  yellow: string;
  blue: string;
  magenta: string;
  cyan: string;
  orange?: string;
  accent?: string;
  /** Exact values for any color, where the scheme has one. */
  set?: Partial<ThemeColors>;
}

/** A whole theme from a palette: surfaces step away from the background,
 * text steps toward it, statuses and highlighting take the ANSI hues. */
export function fromPalette(p: Palette): ThemeColors {
  const dark = p.kind === "dark";
  const bg = normalize(p.bg) ?? (dark ? "#1b1f24" : "#f8f9fb");
  const fg = normalize(p.fg) ?? (dark ? "#e6eaf0" : "#1b1f24");
  const accent = normalize(p.accent ?? p.blue) ?? fg;
  const base: ThemeColors = {
    canvas: dark ? mix(bg, "#000000", 0.22) : mix(bg, fg, 0.06),
    surface: bg,
    raised: dark ? mix(bg, fg, 0.05) : mix(bg, "#ffffff", 0.6),
    sunken: dark ? mix(bg, "#000000", 0.12) : mix(bg, fg, 0.035),
    border: mix(bg, fg, 0.12),
    borderStrong: mix(bg, fg, dark ? 0.2 : 0.21),
    text: fg,
    muted: mix(fg, bg, dark ? 0.3 : 0.25),
    subtle: mix(fg, bg, dark ? 0.5 : 0.45),
    accent,
    onAccent: contrast(bg, accent) >= 4.5 ? bg : readable(accent, ["#ffffff", "#000000"]),
    pass: p.green,
    fail: p.red,
    skip: p.yellow,
    idle: mix(bg, fg, dark ? 0.2 : 0.25),
    synHeader: p.magenta,
    synSetting: p.blue,
    synName: fg,
    synKeyword: accent,
    synArgument: mix(fg, bg, 0.15),
    synVariable: p.orange ?? p.yellow,
    synComment: "",
    synControl: p.red,
    synTag: p.cyan,
  };
  base.synComment = base.subtle;
  const colors = { ...base, ...p.set };
  for (const key of COLOR_KEYS) colors[key] = normalize(colors[key]) ?? base[key];
  return colors;
}

const theme = (id: string, name: string, p: Palette): Theme => ({
  id,
  name,
  kind: p.kind,
  colors: fromPalette(p),
  builtin: true,
});

export const BUILTIN_THEMES: Theme[] = [
  {
    id: "robotrun-light",
    name: "RobotRun Light",
    kind: "light",
    builtin: true,
    colors: {
      canvas: "#eef0f4",
      surface: "#f8f9fb",
      raised: "#ffffff",
      sunken: "#f1f3f6",
      border: "#e1e4ea",
      borderStrong: "#c9ced8",
      text: "#1b1f24",
      muted: "#5b6573",
      subtle: "#8a93a1",
      accent: "#4f5bd5",
      onAccent: "#ffffff",
      pass: "#1a7f37",
      fail: "#cf222e",
      skip: "#bf8700",
      idle: "#b4bcc8",
      synHeader: "#8250df",
      synSetting: "#0969da",
      synName: "#1b1f24",
      synKeyword: "#4f5bd5",
      synArgument: "#3f4a58",
      synVariable: "#b35900",
      synComment: "#8a93a1",
      synControl: "#cf222e",
      synTag: "#1b7c83",
    },
  },
  {
    id: "robotrun-dark",
    name: "RobotRun Dark",
    kind: "dark",
    builtin: true,
    colors: {
      canvas: "#0b0e13",
      surface: "#11151c",
      raised: "#171c24",
      sunken: "#0d1117",
      border: "#232a35",
      borderStrong: "#313a47",
      text: "#e6eaf0",
      muted: "#98a2b3",
      subtle: "#667085",
      accent: "#8b93ff",
      onAccent: "#0b0e13",
      pass: "#3fb950",
      fail: "#f85149",
      skip: "#d29922",
      idle: "#3a4350",
      synHeader: "#d2a8ff",
      synSetting: "#79c0ff",
      synName: "#e6eaf0",
      synKeyword: "#8b93ff",
      synArgument: "#c3cad5",
      synVariable: "#ffa657",
      synComment: "#667085",
      synControl: "#ff7b72",
      synTag: "#56d4dd",
    },
  },
  theme("gruvbox-dark", "Gruvbox Dark", {
    kind: "dark",
    bg: "#282828",
    fg: "#ebdbb2",
    red: "#fb4934",
    green: "#b8bb26",
    yellow: "#fabd2f",
    blue: "#83a598",
    magenta: "#d3869b",
    cyan: "#8ec07c",
    orange: "#fe8019",
    set: {
      canvas: "#1d2021",
      raised: "#32302f",
      sunken: "#1d2021",
      border: "#3c3836",
      borderStrong: "#504945",
      muted: "#bdae93",
      subtle: "#928374",
      idle: "#504945",
      synKeyword: "#8ec07c",
      synTag: "#fabd2f",
    },
  }),
  theme("gruvbox-light", "Gruvbox Light", {
    kind: "light",
    bg: "#fbf1c7",
    fg: "#3c3836",
    red: "#9d0006",
    green: "#79740e",
    yellow: "#b57614",
    blue: "#076678",
    magenta: "#8f3f71",
    cyan: "#427b58",
    orange: "#af3a03",
    set: {
      canvas: "#f2e5bc",
      raised: "#f9f5d7",
      sunken: "#f2e5bc",
      border: "#ebdbb2",
      borderStrong: "#d5c4a1",
      muted: "#665c54",
      subtle: "#928374",
      idle: "#d5c4a1",
      onAccent: "#fbf1c7",
      synKeyword: "#427b58",
      synTag: "#b57614",
    },
  }),
  theme("catppuccin-mocha", "Catppuccin Mocha", {
    kind: "dark",
    bg: "#1e1e2e",
    fg: "#cdd6f4",
    red: "#f38ba8",
    green: "#a6e3a1",
    yellow: "#f9e2af",
    blue: "#89b4fa",
    magenta: "#f5c2e7",
    cyan: "#94e2d5",
    orange: "#fab387",
    accent: "#cba6f7",
    set: {
      canvas: "#11111b",
      sunken: "#181825",
      border: "#313244",
      borderStrong: "#45475a",
      muted: "#a6adc8",
      subtle: "#7f849c",
      idle: "#45475a",
    },
  }),
  theme("catppuccin-latte", "Catppuccin Latte", {
    kind: "light",
    bg: "#eff1f5",
    fg: "#4c4f69",
    red: "#d20f39",
    green: "#40a02b",
    yellow: "#df8e1d",
    blue: "#1e66f5",
    magenta: "#ea76cb",
    cyan: "#179299",
    orange: "#fe640b",
    accent: "#8839ef",
    set: {
      canvas: "#dce0e8",
      sunken: "#e6e9ef",
      border: "#ccd0da",
      borderStrong: "#bcc0cc",
      muted: "#6c6f85",
      subtle: "#8c8fa1",
      idle: "#bcc0cc",
    },
  }),
  theme("tokyo-night", "Tokyo Night", {
    kind: "dark",
    bg: "#1a1b26",
    fg: "#c0caf5",
    red: "#f7768e",
    green: "#9ece6a",
    yellow: "#e0af68",
    blue: "#7aa2f7",
    magenta: "#bb9af7",
    cyan: "#7dcfff",
    orange: "#ff9e64",
    set: {
      canvas: "#16161e",
      sunken: "#16161e",
      raised: "#1f2335",
      border: "#292e42",
      borderStrong: "#3b4261",
      muted: "#a9b1d6",
      subtle: "#565f89",
      idle: "#3b4261",
    },
  }),
  theme("tokyo-night-day", "Tokyo Night Day", {
    kind: "light",
    bg: "#e1e2e7",
    fg: "#3760bf",
    red: "#f52a65",
    green: "#587539",
    yellow: "#8c6c3e",
    blue: "#2e7de9",
    magenta: "#9854f1",
    cyan: "#007197",
    orange: "#b15c00",
    set: {
      canvas: "#d0d5e3",
      raised: "#e9e9ed",
      border: "#c4c8da",
      borderStrong: "#a8aecb",
      muted: "#6172b0",
      subtle: "#848cb5",
      idle: "#b4b9cf",
    },
  }),
  theme("solarized-dark", "Solarized Dark", {
    kind: "dark",
    bg: "#002b36",
    fg: "#93a1a1",
    red: "#dc322f",
    green: "#859900",
    yellow: "#b58900",
    blue: "#268bd2",
    magenta: "#d33682",
    cyan: "#2aa198",
    orange: "#cb4b16",
    set: { canvas: "#00212b", raised: "#073642", muted: "#839496", subtle: "#586e75", synKeyword: "#859900" },
  }),
  theme("solarized-light", "Solarized Light", {
    kind: "light",
    bg: "#fdf6e3",
    fg: "#586e75",
    red: "#dc322f",
    green: "#859900",
    yellow: "#b58900",
    blue: "#268bd2",
    magenta: "#d33682",
    cyan: "#2aa198",
    orange: "#cb4b16",
    set: { canvas: "#eee8d5", muted: "#657b83", subtle: "#93a1a1", synKeyword: "#859900" },
  }),
  theme("rose-pine", "Rosé Pine", {
    kind: "dark",
    bg: "#191724",
    fg: "#e0def4",
    red: "#eb6f92",
    green: "#9ccfd8",
    yellow: "#f6c177",
    blue: "#9ccfd8",
    magenta: "#c4a7e7",
    cyan: "#9ccfd8",
    orange: "#ebbcba",
    accent: "#c4a7e7",
    set: {
      raised: "#1f1d2e",
      border: "#26233a",
      borderStrong: "#403d52",
      muted: "#908caa",
      subtle: "#6e6a86",
      idle: "#403d52",
      synSetting: "#ebbcba",
    },
  }),
  theme("rose-pine-dawn", "Rosé Pine Dawn", {
    kind: "light",
    bg: "#faf4ed",
    fg: "#575279",
    red: "#b4637a",
    green: "#286983",
    yellow: "#ea9d34",
    blue: "#286983",
    magenta: "#907aa9",
    cyan: "#56949f",
    orange: "#d7827e",
    accent: "#907aa9",
    set: {
      canvas: "#f2e9e1",
      raised: "#fffaf3",
      sunken: "#f4ede8",
      border: "#dfdad9",
      borderStrong: "#cecacd",
      muted: "#797593",
      subtle: "#9893a5",
      idle: "#cecacd",
    },
  }),
  theme("everforest-dark", "Everforest Dark", {
    kind: "dark",
    bg: "#2d353b",
    fg: "#d3c6aa",
    red: "#e67e80",
    green: "#a7c080",
    yellow: "#dbbc7f",
    blue: "#7fbbb3",
    magenta: "#d699b6",
    cyan: "#83c092",
    orange: "#e69875",
    set: {
      canvas: "#232a2e",
      sunken: "#272e33",
      raised: "#343f44",
      border: "#3d484d",
      borderStrong: "#475258",
      muted: "#9da9a0",
      subtle: "#859289",
      idle: "#4f585e",
    },
  }),
  theme("everforest-light", "Everforest Light", {
    kind: "light",
    bg: "#fdf6e3",
    fg: "#5c6a72",
    red: "#f85552",
    green: "#8da101",
    yellow: "#dfa000",
    blue: "#3a94c5",
    magenta: "#df69ba",
    cyan: "#35a77c",
    orange: "#f57d26",
    set: {
      canvas: "#efebd4",
      sunken: "#f4f0d9",
      raised: "#fffbef",
      border: "#e6e2cc",
      borderStrong: "#d8d3ba",
      muted: "#829181",
      subtle: "#939f91",
    },
  }),
  theme("one-dark", "One Dark", {
    kind: "dark",
    bg: "#282c34",
    fg: "#abb2bf",
    red: "#e06c75",
    green: "#98c379",
    yellow: "#e5c07b",
    blue: "#61afef",
    magenta: "#c678dd",
    cyan: "#56b6c2",
    orange: "#d19a66",
    set: {
      canvas: "#21252b",
      sunken: "#21252b",
      raised: "#2c313a",
      border: "#353b45",
      borderStrong: "#3e4451",
      subtle: "#5c6370",
      idle: "#3e4451",
    },
  }),
  theme("one-light", "One Light", {
    kind: "light",
    bg: "#fafafa",
    fg: "#383a42",
    red: "#e45649",
    green: "#50a14f",
    yellow: "#c18401",
    blue: "#4078f2",
    magenta: "#a626a4",
    cyan: "#0184bc",
    orange: "#986801",
    set: { canvas: "#eaeaeb", raised: "#ffffff", sunken: "#f0f0f1", muted: "#696c77", subtle: "#a0a1a7" },
  }),
  theme("nord", "Nord", {
    kind: "dark",
    bg: "#2e3440",
    fg: "#d8dee9",
    red: "#bf616a",
    green: "#a3be8c",
    yellow: "#ebcb8b",
    blue: "#81a1c1",
    magenta: "#b48ead",
    cyan: "#8fbcbb",
    orange: "#d08770",
    accent: "#88c0d0",
    set: {
      canvas: "#242933",
      sunken: "#292e39",
      raised: "#3b4252",
      border: "#3b4252",
      borderStrong: "#434c5e",
      subtle: "#616e88",
      idle: "#4c566a",
    },
  }),
  theme("dracula", "Dracula", {
    kind: "dark",
    bg: "#282a36",
    fg: "#f8f8f2",
    red: "#ff5555",
    green: "#50fa7b",
    yellow: "#f1fa8c",
    blue: "#8be9fd",
    magenta: "#ff79c6",
    cyan: "#8be9fd",
    orange: "#ffb86c",
    accent: "#bd93f9",
    set: {
      canvas: "#21222c",
      sunken: "#21222c",
      border: "#44475a",
      borderStrong: "#565970",
      subtle: "#6272a4",
      idle: "#44475a",
    },
  }),
];

export const DEFAULT_THEME: Record<ThemeKind, string> = {
  light: "robotrun-light",
  dark: "robotrun-dark",
};

/** A theme read from storage or a file, with every color present and valid
 * (missing or broken ones fall back to the default theme of its kind). */
export function sanitize(input: unknown): Theme | null {
  if (!input || typeof input !== "object") return null;
  const raw = input as Record<string, unknown>;
  const kind: ThemeKind = raw.kind === "light" ? "light" : "dark";
  const id = typeof raw.id === "string" && raw.id ? raw.id : null;
  const name = typeof raw.name === "string" && raw.name.trim() ? raw.name.trim().slice(0, 60) : null;
  const colors = raw.colors && typeof raw.colors === "object" ? (raw.colors as Record<string, unknown>) : null;
  if (!id || !name || !colors) return null;
  const fallback = BUILTIN_THEMES.find((t) => t.id === DEFAULT_THEME[kind])!.colors;
  const out = {} as ThemeColors;
  for (const key of COLOR_KEYS) {
    const value = typeof colors[key] === "string" ? normalize(colors[key] as string) : null;
    out[key] = value ?? fallback[key];
  }
  return { id, name, kind, colors: out };
}

export function newThemeId(name: string, taken: Set<string>) {
  const body = name
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");
  const slug = `custom-${body || "theme"}`;
  let id = slug;
  for (let n = 2; taken.has(id); n++) id = `${slug}-${n}`;
  return id;
}
