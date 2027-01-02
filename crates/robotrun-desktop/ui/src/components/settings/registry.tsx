// Every setting, once: where it is, what it is called, what it does, the
// control that changes it and its default. The pages, the search, the "Reset"
// next to a changed setting and the list of changed settings all come from
// this table, so a new setting needs one entry here (and its preference in
// prefs.ts).
import type { ComponentType, ReactNode } from "react";
import {
  ArrowDown,
  ArrowUp,
  Bell,
  FolderTree,
  Keyboard,
  LayoutDashboard,
  type LucideIcon,
  Monitor as SystemIcon,
  MonitorPlay,
  Moon,
  Package,
  Palette,
  Play,
  SlidersHorizontal,
  Sun,
  Type,
  Variable,
  Volume2,
  Wrench,
} from "lucide-react";
import { inDesktopApp } from "../../desktop";
import { keyLabel } from "../../keys";
import {
  allThemes,
  DEFAULTS,
  findTheme,
  LIMITS,
  MONITOR_CARDS,
  type MonitorCard,
  type Prefs,
  setPrefs,
  type SortBy,
  usePrefs,
} from "../../prefs";
import { playRunSound } from "../../sound";
import { command, setView, useStore } from "../../store";
import type { ThemeKind } from "../../themes/themes";
import { Select } from "../Menu";
import { ResultsFolder } from "../ResultsFolder";
import { attemptsLabel } from "../Toolbar";
import { FontField, NumberField, type Options, Segmented, Switch } from "./controls";

export type SectionId =
  | "appearance"
  | "text"
  | "layout"
  | "explorer"
  | "runs"
  | "environment"
  | "robot"
  | "monitor"
  | "notifications"
  | "shortcuts"
  | "advanced";

export interface SectionInfo {
  title: string;
  about: string;
  Icon: LucideIcon;
}

export const SECTIONS: Record<SectionId, SectionInfo> = {
  appearance: { title: "Themes", about: "Light and dark colors. You can import a color scheme or make your own.", Icon: Palette },
  text: { title: "Text & display", about: "How large things are, which fonts they use, and how much moves.", Icon: Type },
  layout: { title: "Layout", about: "Which panes show around the tabs, and where.", Icon: LayoutDashboard },
  explorer: { title: "Explorer & map", about: "How tests are listed, and how the test map draws them.", Icon: FolderTree },
  runs: { title: "Runs & console", about: "What happens before, during and after a run.", Icon: Play },
  environment: { title: "Environment variables", about: "What the environment of your runs has, on top of your own.", Icon: Variable },
  robot: { title: "Robot options", about: "Every option of the robot command, and what it does. Set the ones you need.", Icon: SlidersHorizontal },
  monitor: { title: "Monitor", about: "The full-window live dashboard for long runs.", Icon: MonitorPlay },
  notifications: { title: "Notifications", about: "How RobotRun tells you what happened.", Icon: Bell },
  shortcuts: { title: "Shortcuts", about: "What the keyboard does.", Icon: Keyboard },
  advanced: { title: "Backup & reset", about: "Move your settings to another computer, or go back to the defaults.", Icon: Wrench },
};

export const NAV: { title: string; sections: SectionId[] }[] = [
  { title: "Interface", sections: ["appearance", "text", "layout"] },
  { title: "Tests", sections: ["explorer", "runs", "robot", "environment", "monitor", "notifications"] },
  { title: "RobotRun", sections: ["shortcuts", "advanced"] },
];

/** Section names of earlier versions, still in links and bookmarks. */
const FORMER: Record<string, SectionId> = { map: "explorer", console: "runs" };

export function sectionOf(name: string): SectionId {
  return name in SECTIONS ? (name as SectionId) : (FORMER[name] ?? "appearance");
}

export interface ControlProps {
  label: string;
  describedBy?: string;
}

/** How a setting is read, changed and put back. */
interface Binding {
  Control?: ComponentType<ControlProps>;
  value?: (prefs: Prefs) => unknown;
  /** The change that puts the default back. */
  restore?: (prefs: Prefs) => Partial<Prefs>;
  /** The default, in words. */
  standard?: string;
}

export interface Setting extends Binding {
  section: SectionId;
  group?: string;
  label: string;
  hint?: ReactNode | ((prefs: Prefs) => ReactNode);
  /** Other words someone may search for. */
  keywords?: string;
  /** Found by the search, but laid out by its page rather than as a row. */
  custom?: boolean;
  /** Hidden while this is false (it needs an open suite, another choice…). */
  when?: (context: { prefs: Prefs; configured: boolean }) => boolean;
}

// ---- bindings ----

/** A place in the preferences: a key, or a field of one. */
interface Lens<T> {
  get: (prefs: Prefs) => T;
  set: (value: T) => (prefs: Prefs) => Partial<Prefs>;
}
function at<K extends keyof Prefs>(key: K): Lens<Prefs[K]> {
  return { get: (p) => p[key], set: (value) => () => ({ [key]: value }) };
}
function within<K extends "treeSort" | "monitorCards", F extends keyof Prefs[K]>(key: K, field: F): Lens<Prefs[K][F]> {
  return { get: (p) => p[key][field], set: (value) => (p) => ({ [key]: { ...p[key], [field]: value } }) };
}

function bind<T>(lens: Lens<T>, words: (value: T) => string): Binding {
  return {
    value: lens.get,
    restore: (p) => lens.set(lens.get(DEFAULTS))(p),
    standard: words(lens.get(DEFAULTS)),
  };
}

function toggle(lens: Lens<boolean>): Binding {
  return {
    ...bind(lens, (on) => (on ? "on" : "off")),
    Control: (props) => <Switch {...props} on={usePrefs(lens.get)} onChange={(on) => setPrefs(lens.set(on))} />,
  };
}

function number(key: keyof typeof LIMITS, unit: string, step = 1): Binding {
  const [min, max] = LIMITS[key];
  const lens = at(key);
  return {
    ...bind(lens, (n) => (unit === "%" ? `${n}%` : `${n} ${unit}`)),
    Control: (props) => (
      <NumberField {...props} min={min} max={max} step={step} unit={unit} value={usePrefs(lens.get)} onChange={(n) => setPrefs(lens.set(n))} />
    ),
  };
}

function choice<T extends string>(lens: Lens<T>, options: Options<T> | ((prefs: Prefs) => Options<T>)): Binding {
  const list = (prefs: Prefs) => (typeof options === "function" ? options(prefs) : options);
  return {
    ...bind(lens, (value) => list(DEFAULTS).find(([v]) => v === value)?.[1] ?? value),
    Control: (props) => {
      const prefs = usePrefs();
      return <Segmented {...props} value={lens.get(prefs)} options={list(prefs)} onChange={(value) => setPrefs(lens.set(value))} />;
    },
  };
}

function font(key: "uiFont" | "codeFont", known: readonly string[]): Binding {
  const lens = at(key);
  return {
    ...bind(lens, () => "the system's"),
    Control: (props) => <FontField {...props} known={known} value={usePrefs(lens.get)} onChange={(name) => setPrefs(lens.set(name))} />,
  };
}

function theme(kind: ThemeKind): Binding {
  const lens = at(kind === "dark" ? "darkTheme" : "lightTheme");
  return {
    ...bind(lens, (id) => findTheme(id, kind, DEFAULTS).name),
    Control: (props) => {
      const prefs = usePrefs();
      const options = allThemes(prefs)
        .filter((t) => t.kind === kind)
        .map((t) => [t.id, t.name] as const);
      return <Select {...props} value={findTheme(lens.get(prefs), kind, prefs).id} options={options} onChange={(id) => setPrefs(lens.set(id))} />;
    },
  };
}

const direction: Lens<"ascending" | "descending"> = {
  get: (p) => (p.treeSort.descending ? "descending" : "ascending"),
  set: (value) => (p) => ({ treeSort: { ...p.treeSort, descending: value === "descending" } }),
};

const UI_FONTS = [
  "Inter", "SF Pro Text", "Helvetica Neue", "Avenir Next", "Segoe UI", "Roboto", "Ubuntu", "Cantarell", "Noto Sans",
  "Open Sans", "IBM Plex Sans", "Source Sans 3", "Atkinson Hyperlegible", "OpenDyslexic", "Verdana", "Arial",
] as const;
const CODE_FONTS = [
  "JetBrains Mono", "Fira Code", "SF Mono", "Menlo", "Monaco", "Cascadia Code", "Consolas", "Source Code Pro",
  "IBM Plex Mono", "Hack", "Iosevka", "Geist Mono", "Ubuntu Mono", "DejaVu Sans Mono", "Roboto Mono", "Noto Sans Mono",
  "Inconsolata", "Victor Mono", "Berkeley Mono", "MesloLGS NF", "Courier New",
] as const;

const SORT_EXAMPLES: Record<SortBy, string> = {
  natural: "Numbers count as numbers: T1, T2, T10, T20.",
  lexical: "Letter by letter: T1, T10, T2, T20.",
  modified: "By when each suite file was last changed.",
};

// ---- controls of their own ----

function RunSoundControl(props: ControlProps) {
  const value = usePrefs((p) => p.runSound);
  return (
    <>
      <button className="btn sm ghost" title="Hear it" onClick={() => playRunSound(value !== "failures")}>
        <Volume2 size={13} /> Try it
      </button>
      <Segmented
        {...props}
        value={value}
        onChange={(runSound) => setPrefs({ runSound })}
        options={[
          ["off", "Off"],
          ["failures", "Failures only"],
          ["always", "Every run"],
        ]}
      />
    </>
  );
}

function RerunControl(props: ControlProps) {
  const attempts = useStore((s) => s.s?.run.rerunFailed ?? 0);
  return (
    <Segmented
      {...props}
      value={String(attempts)}
      onChange={(value) => command({ kind: "setRerunFailed", attempts: Number(value) })}
      options={[0, 1, 2, 3].map((n) => [String(n), attemptsLabel(n)] as const)}
    />
  );
}

function PythonControl(props: ControlProps) {
  const env = useStore((s) => s.s?.environments.current);
  const name = env?.kind === "environment" ? (env.name ?? env.interpreter) : env?.kind === "command" ? env.program : "Resolving…";
  return (
    <>
      <span className="mono value-text truncate" title={name}>
        {name}
      </span>
      <button className="btn sm" aria-label={`Change the ${props.label}`} onClick={() => setView({ settings: false, envPicker: true })}>
        <Package size={13} /> Change…
      </button>
    </>
  );
}

const MONITOR_HINTS: Record<MonitorCard, string> = {
  now: "The test running at the moment, and for how long.",
  failures: "Failed tests and their messages, as they come in.",
  pace: "Tests finished over time.",
  latest: "The last tests to finish.",
  stats: "Pass rate, throughput and test durations.",
  slowest: "The tests that took longest.",
  suites: "Progress of each suite file.",
  trend: "Passed and failed tests of the last runs.",
};

const monitorCards = Object.fromEntries(
  MONITOR_CARDS.map(([card, label]) => [
    `card-${card}`,
    { section: "monitor", group: "Cards", label, hint: MONITOR_HINTS[card], keywords: "show hide card", ...toggle(within("monitorCards", card)) },
  ]),
) as Record<string, Setting>;

// ---- the table ----

export const SETTINGS: Record<string, Setting> = {
  mode: {
    section: "appearance",
    label: "Color mode",
    hint: "System follows your computer's setting.",
    keywords: "appearance dark light night day",
    ...choice(at("mode"), [
      ["system", "System", SystemIcon],
      ["light", "Light", Sun],
      ["dark", "Dark", Moon],
    ]),
  },
  darkTheme: {
    section: "appearance",
    label: "Dark theme",
    hint: "Shown in dark mode.",
    keywords: "colors scheme gruvbox catppuccin tokyo nord dracula",
    custom: true,
    ...theme("dark"),
  },
  lightTheme: {
    section: "appearance",
    label: "Light theme",
    hint: "Shown in light mode.",
    keywords: "colors scheme gruvbox catppuccin solarized",
    custom: true,
    ...theme("light"),
  },
  importTheme: { section: "appearance", label: "Import, create or edit a theme", keywords: "vs code base16 terminal iterm alacritty kitty color scheme custom export", custom: true },

  textSize: {
    section: "text",
    group: "Text",
    label: "Text size",
    hint: "Text across the window. Icons and spacing stay as they are.",
    keywords: "font size bigger smaller letters",
    ...number("textSize", "px"),
  },
  uiFont: { section: "text", group: "Text", label: "Interface font", hint: "Menus, lists and buttons.", keywords: "typeface family", ...font("uiFont", UI_FONTS) },
  codeSize: {
    section: "text",
    group: "Text",
    label: "Code text size",
    hint: "The console and test source.",
    keywords: "font size console terminal bigger smaller",
    ...number("codeSize", "px"),
  },
  codeFont: {
    section: "text",
    group: "Text",
    label: "Code font",
    hint: "The console, test source, paths and commands.",
    keywords: "monospace typeface family console terminal",
    ...font("codeFont", CODE_FONTS),
  },
  uiScale: {
    section: "text",
    group: "Display",
    label: "Zoom",
    hint: inDesktopApp()
      ? `Everything together: text, icons and spacing. Also ${keyLabel("mod+=")} and ${keyLabel("mod+-")}, or ${keyLabel("mod+0")} for 100%.`
      : "Everything together: text, icons and spacing. It adds to the browser's own zoom.",
    keywords: "interface size scale bigger smaller magnify",
    ...number("uiScale", "%", 10),
  },
  motion: {
    section: "text",
    group: "Display",
    label: "Animations",
    hint: "Reduced stops pulsing, glowing and sliding. System follows your computer's setting.",
    keywords: "reduce motion accessibility",
    ...choice(at("motion"), [
      ["system", "System"],
      ["full", "On"],
      ["reduced", "Reduced"],
    ]),
  },
  timeFormat: {
    section: "text",
    group: "Display",
    label: "Clock",
    hint: (p) => (p.timeFormat === "24h" ? "Times read 14:05." : "Times read 2:05 pm."),
    keywords: "time format am pm hours",
    ...choice(at("timeFormat"), [
      ["24h", "24-hour"],
      ["12h", "12-hour"],
    ]),
  },

  panes: {
    section: "layout",
    label: "Panes",
    hint: "Move, show or hide the explorer, dashboard and failures feed.",
    keywords: "dock left right top bottom hide show explorer dashboard failures drag arrange",
    custom: true,
    value: (p) => p.layout,
    restore: () => ({ layout: DEFAULTS.layout }),
    standard: "explorer left, dashboard top, failures right",
  },
  focus: {
    section: "layout",
    group: "Focus",
    label: "Room for the tabs",
    hint: `Tall folds away the panes above and below the tabs, Full hides every pane. ${keyLabel("mod+shift+enter")} switches at any time.`,
    keywords: "focus mode maximize full tall details console results",
    ...choice(at("pane"), [
      ["split", "Normal"],
      ["tall", "Tall"],
      ["full", "Full"],
    ]),
  },

  sortBy: {
    section: "explorer",
    group: "Order",
    label: "Sort by",
    hint: (p) => `${SORT_EXAMPLES[p.treeSort.by]} Tests inside a file keep Robot's order.`,
    keywords: "order natural name date modified alphabetical",
    ...choice(within("treeSort", "by"), [
      ["lexical", "Name"],
      ["natural", "Natural"],
      ["modified", "Last changed"],
    ]),
  },
  sortDirection: {
    section: "explorer",
    group: "Order",
    label: "Direction",
    keywords: "order ascending descending reverse newest oldest",
    ...choice(direction, (p) =>
      p.treeSort.by === "modified"
        ? [
            ["ascending", "Oldest first", ArrowUp],
            ["descending", "Newest first", ArrowDown],
          ]
        : [
            ["ascending", "A to Z", ArrowUp],
            ["descending", "Z to A", ArrowDown],
          ],
    ),
  },
  foldersFirst: { section: "explorer", group: "Order", label: "Folders first", hint: "Keep folders above suite files.", keywords: "directories order", ...toggle(within("treeSort", "directoriesFirst")) },
  density: {
    section: "explorer",
    group: "List",
    label: "Row spacing",
    hint: "Compact fits more tests on the screen.",
    keywords: "density height compact relaxed",
    ...choice(at("density"), [
      ["compact", "Compact"],
      ["normal", "Normal"],
      ["relaxed", "Relaxed"],
    ]),
  },
  followRunning: { section: "explorer", group: "List", label: "Follow the running test", hint: "Scroll the explorer to the test running now.", keywords: "auto scroll", ...toggle(at("followRunning")) },
  mapView: {
    section: "explorer",
    group: "Test map",
    label: "Group tests",
    hint: "By suite file, or all together in the order they run.",
    keywords: "heat map family whole",
    ...choice(at("mapView"), [
      ["family", "By suite file"],
      ["whole", "All together"],
    ]),
  },
  mapFailedFirst: {
    section: "explorer",
    group: "Test map",
    label: "Failed suites first",
    hint: "Move suite files with failures to the top of the map.",
    keywords: "heat map order",
    when: ({ prefs }) => prefs.mapView === "family",
    ...toggle(at("mapFailedFirst")),
  },
  mapCell: {
    section: "explorer",
    group: "Test map",
    label: "Square size",
    hint: "Auto uses smaller squares for larger suites. The monitor always fits its screen.",
    keywords: "heat map cell tile",
    ...choice(at("mapCell"), [
      ["auto", "Auto"],
      ["small", "Small"],
      ["medium", "Medium"],
      ["large", "Large"],
    ]),
  },

  reviewRuns: {
    section: "runs",
    group: "Before a run",
    label: "Review before running",
    hint: "Show the tests and the command first. When off, Run starts at once, unless something is wrong.",
    keywords: "confirm ask dialog command",
    ...toggle(at("reviewRuns")),
  },
  runStartView: {
    section: "runs",
    group: "During and after",
    label: "When a run starts, show",
    keywords: "console monitor tab switch automatically",
    ...choice(at("runStartView"), [
      ["stay", "No change"],
      ["console", "Console"],
      ["monitor", "Monitor"],
    ]),
  },
  autoResults: {
    section: "runs",
    group: "During and after",
    label: "Show results when a run ends",
    hint: "Only if the console is still showing.",
    keywords: "tab switch automatically",
    ...toggle(at("autoResults")),
  },
  consoleWrap: { section: "runs", group: "Console", label: "Wrap long lines", hint: "When off, long lines scroll sideways.", keywords: "console word wrap", ...toggle(at("consoleWrap")) },
  rerunFailed: {
    section: "runs",
    group: "This test suite",
    label: "Rerun failures automatically",
    hint: "Run failed tests again when a run ends. Kept with the suite and shared with the terminal UI.",
    keywords: "retry flaky attempts",
    when: ({ configured }) => configured,
    Control: RerunControl,
  },
  python: {
    section: "runs",
    group: "This test suite",
    label: "Python environment",
    hint: "The interpreter that runs Robot Framework.",
    keywords: "venv virtual interpreter robot",
    when: ({ configured }) => configured,
    Control: PythonControl,
  },
  resultsFolder: {
    section: "runs",
    group: "This test suite",
    label: "Results folder",
    hint: "Each run gets its own folder here, with output.xml, log.html and report.html. History shows the runs of this folder. Kept with the suite and shared with the terminal UI.",
    keywords: "output directory path outputdir history save where location robotrun",
    when: ({ configured }) => configured,
    Control: ResultsFolder,
  },

  envVariables: { section: "environment", label: "Environment variables", hint: "Set, change or unset variables for the next run or every run.", keywords: "env path secret override", custom: true },
  robotOptions: { section: "robot", label: "Robot Framework options", hint: "Every option of the robot command, for the next run or every run.", keywords: "loglevel include exclude pythonpath listener arguments splitlog report override", custom: true },

  wakeLock: {
    section: "monitor",
    group: "Screen",
    label: "Keep the screen awake",
    hint: "While the monitor is open, where the system allows it.",
    keywords: "sleep dim lock",
    ...toggle(at("monitorWakeLock")),
  },
  ...monitorCards,

  toasts: {
    section: "notifications",
    group: "Messages",
    label: "Pop-up messages",
    hint: "The bell in the title bar keeps every message either way.",
    keywords: "toast notification alert mute",
    ...choice(at("toasts"), [
      ["all", "All"],
      ["errors", "Errors only"],
      ["none", "None"],
    ]),
  },
  toastSeconds: {
    section: "notifications",
    group: "Messages",
    label: "Hide messages after",
    hint: "Errors stay until you close them.",
    keywords: "toast notification duration time seconds",
    when: ({ prefs }) => prefs.toasts === "all",
    ...number("toastSeconds", "s"),
  },
  runSound: {
    section: "notifications",
    group: "Sound",
    label: "Sound when a run ends",
    hint: "Two rising notes when every test passed, falling when some failed.",
    keywords: "audio beep chime alert finished",
    ...bind(at("runSound"), () => "off"),
    Control: RunSoundControl,
  },

  shortcuts: { section: "shortcuts", label: "Keyboard shortcuts", hint: "Every key RobotRun listens to.", keywords: "keys hotkeys bindings", custom: true },
  export: { section: "advanced", label: "Export settings", hint: "Save everything here as one file.", keywords: "backup save file", custom: true },
  import: { section: "advanced", label: "Import settings", hint: "Load a file exported from RobotRun.", keywords: "backup restore file load", custom: true },
  resetAll: { section: "advanced", label: "Reset all settings", hint: "Go back to how RobotRun was installed.", keywords: "default factory restore vanilla", custom: true },
};

/** Whether a setting's value is not the default. */
export function isChanged(setting: Setting, prefs: Prefs) {
  return !!setting.value && JSON.stringify(setting.value(prefs)) !== JSON.stringify(setting.value(DEFAULTS));
}

export function restore(settings: Setting[]) {
  setPrefs((prefs) => {
    let next = prefs;
    for (const setting of settings) if (setting.restore) next = { ...next, ...setting.restore(next) };
    return next;
  });
}

/** The settings whose words all appear in what is known about them, the ones
 * matching by name first. */
export function searchSettings(query: string): [string, Setting][] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const hits: { entry: [string, Setting]; rank: number }[] = [];
  for (const entry of Object.entries(SETTINGS)) {
    const [, s] = entry;
    const label = s.label.toLowerCase();
    const hint = typeof s.hint === "string" ? s.hint : "";
    const all = [label, s.keywords, SECTIONS[s.section].title, s.group, hint].join(" ").toLowerCase();
    if (!words.every((word) => all.includes(word))) continue;
    hits.push({ entry, rank: label.startsWith(words[0]) ? 0 : words.every((word) => label.includes(word)) ? 1 : 2 });
  }
  return hits.sort((a, b) => a.rank - b.rank).map((hit) => hit.entry);
}
