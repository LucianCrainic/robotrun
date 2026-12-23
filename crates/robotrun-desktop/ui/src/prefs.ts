/** The user's preferences: themes, pane layout and view options.
 *
 * Kept by the server (`web-settings.json` in the config folder), so they
 * survive the desktop app's new port each launch and follow every open
 * browser; `localStorage` holds a copy for the first paint. */
import { useEffect, useState } from "react";
import { create } from "zustand";
import { BUILTIN_THEMES, DEFAULT_THEME, sanitize, type Theme, type ThemeKind, tokens } from "./themes/themes";
import { send, toast } from "./store";

export type ThemePref = "system" | "light" | "dark";
export type PaneSize = "split" | "tall" | "full";
export type MapView = "family" | "whole";
/** Largest cell of the dashboard's test map; `auto` follows the test count. */
export type MapCell = "auto" | "small" | "medium" | "large";
/** `system` follows the OS's "reduce motion". */
export type Motion = "system" | "full" | "reduced";
export type TimeFormat = "24h" | "12h";
export type Density = "compact" | "normal" | "relaxed";
/** Where the window goes when a run starts. */
export type RunStartView = "stay" | "console" | "monitor";
export type RunSound = "off" | "failures" | "always";
/** Which messages pop up; the notification center keeps them all. */
export type ToastLevel = "all" | "errors" | "none";

/** The explorer's order of directories and suite files (tests keep their
 * source order). The server applies it: it builds the tree (ADR 0003 D1). */
export type SortBy = "natural" | "lexical" | "modified";
export interface TreeSort {
  by: SortBy;
  descending: boolean;
  directoriesFirst: boolean;
}
/** The order of every earlier version. */
export const DEFAULT_TREE_SORT: TreeSort = { by: "lexical", descending: false, directoriesFirst: true };

/** Panes that can move; the tabs (details, console, results…) stay central. */
export type PaneId = "explorer" | "dashboard" | "failures";
export const PANES: PaneId[] = ["explorer", "dashboard", "failures"];
export const PANE_NAMES: Record<PaneId, string> = {
  explorer: "Test explorer",
  dashboard: "Dashboard",
  failures: "Failures feed",
};
/** Left and right are columns beside the tabs; top and bottom sit above and
 * below them. */
export type Dock = "left" | "right" | "top" | "bottom";
export const DOCKS: Dock[] = ["left", "top", "bottom", "right"];

export interface Layout {
  dock: Record<PaneId, Dock>;
  /** Order of the panes within a dock (top to bottom, left to right). */
  order: PaneId[];
  hidden: PaneId[];
}

export type MonitorCard = "now" | "failures" | "pace" | "latest" | "stats" | "slowest" | "suites" | "trend";
export const MONITOR_CARDS: [MonitorCard, string][] = [
  ["now", "Now running"],
  ["failures", "Failures"],
  ["pace", "Pace"],
  ["latest", "Latest"],
  ["stats", "Statistics"],
  ["slowest", "Slowest tests"],
  ["suites", "Suites"],
  ["trend", "Recent runs"],
];
/** The cards of the strip under the heat map; the others form the side column. */
export const MONITOR_STRIP: MonitorCard[] = ["stats", "slowest", "suites", "trend"];

export interface Prefs {
  mode: ThemePref;
  lightTheme: string;
  darkTheme: string;
  customThemes: Theme[];
  layout: Layout;
  /** Dock sizes (`left`, `right`: width; `top`, `bottom`: height) and the
   * share of each pane in a dock it shares (`share.<pane>`). */
  sizes: Record<string, number>;
  pane: PaneSize;
  mapView: MapView;
  mapFailedFirst: boolean;
  mapCell: MapCell;
  motion: Motion;
  /** The whole interface's zoom, in percent. */
  uiScale: number;
  /** Interface text size, in px: the `--text-*` tokens grow around it. */
  textSize: number;
  /** Console and source text size, in px. */
  codeSize: number;
  /** Font families; empty for the platform's (theme.css, fonts.css). */
  uiFont: string;
  codeFont: string;
  timeFormat: TimeFormat;
  consoleWrap: boolean;
  /** Show a run's command and tests before it starts. */
  reviewRuns: boolean;
  runStartView: RunStartView;
  /** Show the results when a run ends. */
  autoResults: boolean;
  runSound: RunSound;
  toasts: ToastLevel;
  /** How long a message stays up (errors stay until closed). */
  toastSeconds: number;
  monitorCards: Record<MonitorCard, boolean>;
  monitorWakeLock: boolean;
  treeSort: TreeSort;
  /** The explorer's row height. */
  density: Density;
  /** The explorer scrolls to the test running now. */
  followRunning: boolean;
}

/** Smallest and largest value of each number a user can type. */
export const LIMITS = {
  uiScale: [70, 200],
  textSize: [11, 18],
  codeSize: [8, 32],
  toastSeconds: [1, 60],
} as const satisfies Partial<Record<keyof Prefs, readonly [number, number]>>;

/** The next multiple of 10 up (`step` 1) or down (-1), within the limits. */
export function nextScale(scale: number, step: 1 | -1) {
  const [min, max] = LIMITS.uiScale;
  const next = step > 0 ? Math.floor(scale / 10) * 10 + 10 : Math.ceil(scale / 10) * 10 - 10;
  return Math.min(max, Math.max(min, next));
}

export const DEFAULT_LAYOUT: Layout = {
  dock: { explorer: "left", dashboard: "top", failures: "right" },
  order: ["explorer", "dashboard", "failures"],
  hidden: [],
};

export const DEFAULTS: Prefs = {
  mode: "system",
  lightTheme: DEFAULT_THEME.light,
  darkTheme: DEFAULT_THEME.dark,
  customThemes: [],
  layout: DEFAULT_LAYOUT,
  sizes: { left: 380, right: 320, top: 470, bottom: 300 },
  pane: "split",
  mapView: "family",
  mapFailedFirst: false,
  mapCell: "auto",
  motion: "system",
  uiScale: 100,
  textSize: 13,
  codeSize: 12,
  uiFont: "",
  codeFont: "",
  timeFormat: "24h",
  consoleWrap: false,
  reviewRuns: true,
  runStartView: "console",
  autoResults: true,
  runSound: "off",
  toasts: "all",
  toastSeconds: 4,
  monitorCards: { now: true, failures: true, pace: true, latest: true, stats: true, slowest: true, suites: true, trend: true },
  monitorWakeLock: true,
  treeSort: DEFAULT_TREE_SORT,
  density: "normal",
  followRunning: true,
};

/** A font family's name without what would end the CSS string around it. */
export function cleanFont(name: string) {
  return name.replace(/["\\\n\r;{}]/g, "").slice(0, 80);
}

/** Whatever was stored, made whole and valid: unknown keys dropped, wrong
 * types replaced by defaults, so an old or hand-edited file cannot break
 * the UI. */
export function sanitizePrefs(input: unknown): Prefs {
  const raw = (input && typeof input === "object" ? input : {}) as Record<string, unknown>;
  const out: Prefs = structuredClone(DEFAULTS);
  const take = <K extends keyof Prefs>(key: K, ok: (v: unknown) => boolean) => {
    if (ok(raw[key])) out[key] = raw[key] as Prefs[K];
  };
  const oneOf = (...values: unknown[]) => (v: unknown) => values.includes(v);
  const bool = (v: unknown) => typeof v === "boolean";
  const str = (v: unknown) => typeof v === "string" && v.length > 0;
  take("mode", oneOf("system", "light", "dark"));
  take("lightTheme", str);
  take("darkTheme", str);
  take("pane", oneOf("split", "tall", "full"));
  take("mapView", oneOf("family", "whole"));
  take("mapFailedFirst", bool);
  take("mapCell", oneOf("auto", "small", "medium", "large"));
  take("consoleWrap", bool);
  // Two on/off settings of earlier versions became choices.
  if (raw.reduceMotion === true) out.motion = "reduced";
  take("motion", oneOf("system", "full", "reduced"));
  if (raw.autoConsole === false) out.runStartView = "stay";
  take("runStartView", oneOf("stay", "console", "monitor"));
  take("reviewRuns", bool);
  take("runSound", oneOf("off", "failures", "always"));
  take("toasts", oneOf("all", "errors", "none"));
  take("timeFormat", oneOf("24h", "12h"));
  take("density", oneOf("compact", "normal", "relaxed"));
  take("followRunning", bool);
  if (typeof raw.uiFont === "string") out.uiFont = cleanFont(raw.uiFont);
  if (typeof raw.codeFont === "string") out.codeFont = cleanFont(raw.codeFont);
  take("autoResults", bool);
  take("monitorWakeLock", bool);
  for (const [key, [min, max]] of Object.entries(LIMITS) as [keyof typeof LIMITS, readonly [number, number]][]) {
    const value = raw[key];
    if (typeof value === "number" && Number.isInteger(value) && value >= min && value <= max) out[key] = value;
  }
  if (Array.isArray(raw.customThemes)) {
    const seen = new Set(BUILTIN_THEMES.map((t) => t.id));
    out.customThemes = raw.customThemes
      .map(sanitize)
      .filter((t): t is Theme => !!t && !seen.has(t.id) && !!seen.add(t.id));
  }
  if (raw.sizes && typeof raw.sizes === "object") {
    for (const [key, value] of Object.entries(raw.sizes)) {
      if (typeof value === "number" && Number.isFinite(value) && value > 0) out.sizes[key] = value;
    }
  }
  if (raw.monitorCards && typeof raw.monitorCards === "object") {
    const cards = raw.monitorCards as Record<string, unknown>;
    for (const key of Object.keys(out.monitorCards) as MonitorCard[]) {
      if (typeof cards[key] === "boolean") out.monitorCards[key] = cards[key] as boolean;
    }
  }
  const sort = raw.treeSort as Partial<TreeSort> | undefined;
  if (sort && typeof sort === "object") {
    if (["natural", "lexical", "modified"].includes(sort.by as string)) out.treeSort.by = sort.by as SortBy;
    if (typeof sort.descending === "boolean") out.treeSort.descending = sort.descending;
    if (typeof sort.directoriesFirst === "boolean") out.treeSort.directoriesFirst = sort.directoriesFirst;
  }
  const layout = raw.layout as Partial<Layout> | undefined;
  if (layout && typeof layout === "object") {
    for (const pane of PANES) {
      const dock = layout.dock?.[pane];
      if (DOCKS.includes(dock as Dock)) out.layout.dock[pane] = dock as Dock;
    }
    if (Array.isArray(layout.order)) {
      const order = layout.order.filter((p): p is PaneId => PANES.includes(p as PaneId));
      out.layout.order = [...new Set([...order, ...PANES])];
    }
    if (Array.isArray(layout.hidden)) {
      out.layout.hidden = [...new Set(layout.hidden.filter((p): p is PaneId => PANES.includes(p as PaneId)))];
    }
  }
  return out;
}

// ---- the store ----

const LOCAL_KEY = "robotrun.prefs";

/** First paint: the local copy, else the keys older versions kept. */
function initial(): Prefs {
  try {
    const local = localStorage.getItem(LOCAL_KEY);
    if (local) return sanitizePrefs(JSON.parse(local));
    const old = (key: string) => {
      const value = localStorage.getItem(`robotrun.${key}`);
      return value === null ? undefined : JSON.parse(value);
    };
    return sanitizePrefs({
      mode: old("theme"),
      pane: old("pane"),
      mapView: old("mapView"),
      mapFailedFirst: old("mapFailedFirst"),
      sizes: { left: old("size.explorer"), right: old("size.failures"), top: old("size.dashboard") },
    });
  } catch {
    return structuredClone(DEFAULTS);
  }
}

export const usePrefs = create<Prefs>(initial);

/** This browser's id: the server echoes a save to everyone, and the sender
 * skips its own echo. */
const CLIENT = Math.random().toString(36).slice(2);
let saveTimer: ReturnType<typeof setTimeout> | null = null;
/** Whether the server's copy has been read (before that, nothing is saved:
 * the local copy may be older than the server's). */
let synced = false;

function storeLocally(prefs: Prefs) {
  try {
    localStorage.setItem(LOCAL_KEY, JSON.stringify(prefs));
  } catch {
    /* private mode */
  }
}

function saveSoon() {
  if (saveTimer) clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    saveTimer = null;
    if (synced) send({ type: "saveSettings", settings: usePrefs.getState(), from: CLIENT });
  }, 350);
}

/** Change preferences; they are applied at once and saved shortly after
 * (drags and color pickers change them many times a second). */
export function setPrefs(partial: Partial<Prefs> | ((prefs: Prefs) => Partial<Prefs>)) {
  usePrefs.setState(partial);
  storeLocally(usePrefs.getState());
  saveSoon();
}

/** The panes and their sizes as shipped. */
export function resetLayout() {
  resetPrefs(["layout", "sizes", "pane"]);
}

export function resetPrefs(keys?: (keyof Prefs)[]) {
  const fresh = structuredClone(DEFAULTS);
  setPrefs(keys ? Object.fromEntries(keys.map((k) => [k, fresh[k]])) : fresh);
}

/** A `settings` message: the server's copy, on connect or after another
 * browser saved. */
export function receiveSettings(settings: unknown, from: string | undefined, error: string | undefined) {
  if (from === CLIENT) return;
  if (error) toast(`Settings: ${error}`, true);
  if (settings === null || settings === undefined) {
    // Nothing on the server yet: this browser's preferences become the first copy.
    if (!synced && !error) {
      synced = true;
      send({ type: "saveSettings", settings: usePrefs.getState(), from: CLIENT });
    }
    synced = true;
    return;
  }
  synced = true;
  // A change of ours still waiting to be saved wins over an older copy.
  if (saveTimer) return;
  const prefs = sanitizePrefs(settings);
  usePrefs.setState(prefs, true);
  storeLocally(prefs);
}

/** After a reconnect the server's copy is read again before saving. */
export function onDisconnect() {
  synced = false;
}

// ---- themes ----

export function allThemes(prefs: Pick<Prefs, "customThemes"> = usePrefs.getState()): Theme[] {
  return [...BUILTIN_THEMES, ...prefs.customThemes];
}

export function findTheme(id: string, kind: ThemeKind, prefs: Pick<Prefs, "customThemes"> = usePrefs.getState()): Theme {
  const themes = allThemes(prefs);
  return (
    themes.find((t) => t.id === id && t.kind === kind) ??
    themes.find((t) => t.id === DEFAULT_THEME[kind])!
  );
}

/** Whether animations are off: the user's choice, else the OS's. */
export function motionReduced(motion: Motion = usePrefs.getState().motion) {
  return motion === "reduced" || (motion === "system" && window.matchMedia("(prefers-reduced-motion: reduce)").matches);
}

/** The explorer's row height, in px: its density, and room for larger text. */
export function rowHeight({ density, textSize }: Pick<Prefs, "density" | "textSize">) {
  return { compact: 24, normal: 28, relaxed: 34 }[density] + Math.max(0, textSize - DEFAULTS.textSize);
}

export type DisplayPrefs = Pick<Prefs, "textSize" | "codeSize" | "uiFont" | "codeFont" | "motion" | "density">;

/** Set the text sizes, fonts, row height and motion on `<html>`. */
export function applyDisplay(prefs: DisplayPrefs) {
  const root = document.documentElement;
  // Each token's distance from the base size, as theme.css sets them.
  const tokens = { "2xs": -2, xs: -1, sm: 0, base: 1, lg: 5, xl: 7, "2xl": 11 };
  for (const [name, offset] of Object.entries(tokens)) {
    root.style.setProperty(`--text-${name}`, `${prefs.textSize + offset}px`);
  }
  root.style.setProperty("--code-size", `${prefs.codeSize}px`);
  root.style.setProperty("--row-height", `${rowHeight(prefs)}px`);
  for (const [token, font] of [["--font-ui", prefs.uiFont], ["--font-mono", prefs.codeFont]]) {
    const name = cleanFont(font).trim();
    if (name) root.style.setProperty(token, `"${name}", var(${token}-default)`);
    else root.style.removeProperty(token);
  }
  root.toggleAttribute("data-reduce-motion", motionReduced(prefs.motion));
  // The canvas reads its font and text size along with the theme's colors.
  root.dataset.themeRev = String(++themeRev);
}

/** Set every token on `<html>`; `data-theme` keeps the kind for CSS that
 * cares, and `data-theme-rev` changes with every theme or edit, so the
 * canvas knows to re-read its colors. */
export function applyTheme(theme: Theme) {
  const root = document.documentElement;
  for (const [name, value] of Object.entries(tokens(theme))) root.style.setProperty(name, value);
  root.style.colorScheme = theme.kind;
  root.dataset.theme = theme.kind;
  root.dataset.themeRev = String(++themeRev);
}
let themeRev = 0;

/** Whether the OS asks for dark, followed live. */
export function useSystemDark() {
  const [dark, setDark] = useState(() => window.matchMedia("(prefers-color-scheme: dark)").matches);
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const change = () => setDark(media.matches);
    media.addEventListener("change", change);
    return () => media.removeEventListener("change", change);
  }, []);
  return dark;
}

/** The theme to show before React's first render (no flash of the default). */
export function applyInitialTheme() {
  const prefs = usePrefs.getState();
  const dark = prefs.mode === "dark" || (prefs.mode === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  applyTheme(findTheme(dark ? prefs.darkTheme : prefs.lightTheme, dark ? "dark" : "light"));
  applyDisplay(prefs);
}
