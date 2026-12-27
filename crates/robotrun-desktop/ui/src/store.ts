import { create } from "zustand";
import type {
  ClientMessage,
  Command,
  EnvEntryView,
  ProfileView,
  ProjectView,
  ResultsPatch,
  Sections,
  ServerMessage,
  SourceView,
  SuiteEnvironment,
  SuiteProfile,
} from "./protocol";

import { onDisconnect, receiveSettings, usePrefs } from "./prefs";
import { playRunSound } from "./sound";

export type Tab = "details" | "console" | "results" | "history" | "log";

export interface Toast {
  id: number;
  text: string;
  error: boolean;
  at: number;
}

/** A message kept in the notification center (the title bar's bell). */
export interface Notification {
  id: number;
  text: string;
  error: boolean;
  at: number;
}

/** Most notifications kept; older ones drop off. */
const MAX_NOTIFICATIONS = 200;

/** Most console lines a browser keeps (as many as the session). */
const MAX_LOG = 5000;

export interface LogState {
  epoch: number;
  /** Index (within the epoch) of `lines[0]`. */
  base: number;
  lines: [boolean, string][];
  pending: [boolean, string] | null;
}

interface Store {
  connected: boolean;
  everConnected: boolean;
  projectVersion: number;
  project: ProjectView | null;
  /** A test suite is open (else the welcome page shows). */
  configured: boolean;
  /** Browse buttons can open the system's chooser (the desktop app). */
  canPick: boolean;
  s: Sections | null;
  seq: number;
  log: LogState;
  toasts: Toast[];
  /** Every message this window showed, oldest first. */
  notifications: Notification[];
  /** Ids up to this one have been seen in the notification center. */
  notificationsSeen: number;
  sources: Record<number, SourceView | null>;
  profiles: { last: string | null; list: ProfileView[] } | null;
  profilesError: string | null;
  suiteEnvironments: { path: string; list: SuiteEnvironment[] } | null;
  opening: string | null;
  /** The next run's environment, when the overrides panel asked for it. */
  runEnvironment: EnvEntryView[] | null;

  // View state: the browser's own, never sent to the session.
  focused: string | null;
  tab: Tab;
  runMarks: string[];
  envPicker: boolean;
  /** Monitor mode (the wall dashboard) and the settings pane, which floats
   * above it or the workspace; mirrored in the URL as `#monitor` and
   * `#settings`. */
  monitor: boolean;
  settings: boolean;
  /** Settings section shown (`#settings/layout`). */
  settingsSection: string;
  suitesSheet: boolean;
  /** The suites sheet opens on a new suite's form. */
  suitesSheetNew: boolean;
  /** Bumped to ask the explorer to scroll the focused row into view. */
  reveal: number;
}

export const useStore = create<Store>(() => ({
  connected: false,
  everConnected: false,
  projectVersion: 0,
  project: null,
  configured: false,
  canPick: false,
  s: null,
  seq: -1,
  log: { epoch: -1, base: 0, lines: [], pending: null },
  toasts: [],
  notifications: [],
  notificationsSeen: 0,
  sources: {},
  profiles: null,
  profilesError: null,
  suiteEnvironments: null,
  opening: null,
  runEnvironment: null,
  focused: null,
  tab: "details",
  runMarks: [],
  envPicker: false,
  ...fromHash(),
  suitesSheet: false,
  suitesSheetNew: false,
  reveal: 0,
}));

const set = useStore.setState;
const get = useStore.getState;

let toastId = 0;
export function toast(text: string, error = false) {
  const id = ++toastId;
  const at = Date.now();
  set((state) => ({
    // The same text again replaces the older toast instead of stacking.
    toasts: [...state.toasts.filter((t) => t.text !== text).slice(-3), { id, text, error, at }],
    notifications: [...state.notifications, { id, text, error, at }].slice(-MAX_NOTIFICATIONS),
  }));
  if (!error) setTimeout(() => dismissToast(id), usePrefs.getState().toastSeconds * 1000);
}
/** Marks every notification so far as seen (the center was opened). */
export function markNotificationsSeen() {
  set((state) => ({ notificationsSeen: state.notifications.at(-1)?.id ?? state.notificationsSeen }));
}
export function clearNotifications() {
  set((state) => ({ notifications: [], notificationsSeen: state.notifications.at(-1)?.id ?? state.notificationsSeen }));
}
export function dismissToast(id: number) {
  set((state) => ({ toasts: state.toasts.filter((t) => t.id !== id) }));
}

// ---- the connection ----

let socket: WebSocket | null = null;
let pendingProject: Extract<ServerMessage, { type: "project" }> | null = null;
let retry = 0;

export function connect() {
  const url = `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws`;
  const ws = new WebSocket(url);
  socket = ws;
  ws.onopen = () => {
    retry = 0;
    set({ connected: true, everConnected: true });
    send({ type: "profiles" });
    send({ type: "settings" });
  };
  ws.onmessage = (event) => receive(JSON.parse(event.data as string) as ServerMessage);
  ws.onclose = () => {
    if (socket !== ws) return;
    socket = null;
    pendingProject = null;
    onDisconnect();
    for (const answer of saves.values()) answer(LOST);
    saves.clear();
    // Still opening, the server says so again on reconnect.
    set({ connected: false, seq: -1, opening: null });
    // Back off up to 3 s; the server may be restarting.
    setTimeout(connect, Math.min(3000, 250 * 2 ** retry++));
  };
}

export function send(message: ClientMessage) {
  if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify(message));
}
export function command(command: Command) {
  send({ type: "command", command });
}
/** Ask for a run: its review opens first, or the run starts at once when the
 * user turned the review off. The core keeps the review open when the run
 * cannot start, so a problem still shows. */
export function reviewRun(review: Extract<Command, { kind: `review${string}` }>) {
  command(review);
  if (!usePrefs.getState().reviewRuns) command({ kind: "confirmRun" });
}

const picks = new Map<string, (path: string | null) => void>();
let pickId = 0;
/** The system's chooser (desktop app only): a folder or a file, `null` when
 * cancelled. A second request before the first is answered replaces it. */
export function pickPath(directory: boolean, title: string, start?: string | null): Promise<string | null> {
  const purpose = `pick-${++pickId}`;
  for (const resolve of picks.values()) resolve(null);
  picks.clear();
  return new Promise((resolve) => {
    picks.set(purpose, resolve);
    send({ type: "pickPath", purpose, directory, title, start: start ?? null });
  });
}

const LOST = "The connection to RobotRun was lost. Try again.";
const saves = new Map<string, (error: string | null) => void>();
/** Save a test suite; resolves to why it was not saved, or `null`. Every
 * window gets the answer, so the request's id is unique across them. */
export function saveSuite(editing: string | null, profile: SuiteProfile): Promise<string | null> {
  if (socket?.readyState !== WebSocket.OPEN) return Promise.resolve(LOST);
  const request = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
  return new Promise((resolve) => {
    saves.set(request, resolve);
    send({ type: "saveProfile", request, editing, profile });
  });
}

/** The dialog in front, if any. The session's prompts come first: they block
 * the session. */
export function frontDialog(state: Store): "cancel" | "delete" | "review" | "environment" | "suites" | null {
  const dialogs = state.s?.dialogs;
  if (dialogs?.cancelPrompt) return "cancel";
  if (dialogs?.pendingDelete) return "delete";
  if (dialogs?.review) return "review";
  if (state.envPicker) return "environment";
  return state.suitesSheet ? "suites" : null;
}

function receive(message: ServerMessage) {
  switch (message.type) {
    case "project":
      // Held until the full state that follows it: both swap at once.
      pendingProject = message;
      break;
    case "state": {
      const state = get();
      if (message.full) {
        const next = pendingProject;
        pendingProject = null;
        if (!next) {
          const s = message.sections as Sections;
          set({ s, seq: message.seq, runMarks: keptMarks(state.runMarks, s) });
          break;
        }
        const changed = next.version !== state.projectVersion;
        set({
          project: next.project,
          projectVersion: next.version,
          configured: next.configured,
          canPick: next.canPick,
          sources: {},
          s: message.sections as Sections,
          seq: message.seq,
          runMarks: keptMarks(state.runMarks, message.sections as Sections),
          ...(changed && state.projectVersion !== 0
            ? {
                focused: null,
                runMarks: [],
                opening: null,
                log: { epoch: -1, base: 0, lines: [], pending: null },
                toasts: state.toasts.filter((t) => !t.text.startsWith("Opening ")),
              }
            : {}),
        });
      } else if (message.seq > state.seq && state.s) {
        const s = merge(state.s, message.sections);
        set({ s, seq: message.seq, ...(message.sections.history ? { runMarks: keptMarks(state.runMarks, s) } : {}) });
      }
      break;
    }
    case "log":
      receiveLog(message.epoch, message.from, message.lines, message.pending);
      break;
    case "toast":
      toast(message.text, message.error);
      break;
    case "source":
      if (message.source) {
        const source = message.source;
        set((state) => ({ sources: { ...state.sources, [source.test]: source } }));
      }
      break;
    case "profiles":
      set({ profiles: message.profiles, profilesError: message.error ?? null });
      break;
    case "picked": {
      const resolve = picks.get(message.purpose);
      picks.delete(message.purpose);
      resolve?.(message.path);
      break;
    }
    case "suiteEnvironments":
      set({ suiteEnvironments: { path: message.path, list: message.list } });
      break;
    case "profileSaved": {
      const answer = saves.get(message.request);
      saves.delete(message.request);
      answer?.(message.error);
      break;
    }
    case "opening":
      set({ opening: message.name });
      break;
    case "settings":
      receiveSettings(message.settings, message.from ?? undefined, message.error);
      break;
    case "runStarted":
      set((state) => ({ tab: usePrefs.getState().runStartView === "stay" ? state.tab : "console", runMarks: [] }));
      if (usePrefs.getState().runStartView === "monitor") setView({ monitor: true });
      break;
    case "runEnded":
      set((state) => ({
        tab: state.tab === "console" && usePrefs.getState().autoResults ? "results" : state.tab,
      }));
      announceRunEnd();
      break;
    case "showOutput":
      set({ tab: "console" });
      break;
    case "promptEnvironment":
      set({ envPicker: true });
      break;
    case "runEnvironment":
      set({ runEnvironment: message.entries });
      break;
    case "resync":
      socket?.close();
      break;
  }
}

/** The end-of-run sound, once the verdict has arrived: the state follows
 * `runEnded`, and an automatic rerun may start right away (then the last one
 * announces the end). */
function announceRunEnd() {
  setTimeout(() => {
    const run = get().s?.run;
    const { runSound } = usePrefs.getState();
    if (!run || run.active || run.verdict === "cancelled") return;
    const passed = run.verdict === "passed";
    if (runSound === "always" || (runSound === "failures" && !passed)) playRunSound(passed);
  }, 400);
}

function receiveLog(
  epoch: number,
  from: number,
  lines: [boolean, string][],
  pending: [boolean, string] | null,
) {
  set((state) => {
    let log = state.log;
    if (epoch !== log.epoch) log = { epoch, base: from, lines: [], pending: null };
    const end = log.base + log.lines.length;
    // Lines already held are skipped; a gap (missed lines) restarts at `from`.
    let next: [boolean, string][];
    let base = log.base;
    if (from > end) {
      next = lines.slice();
      base = from;
    } else {
      next = log.lines.concat(lines.slice(end - from));
    }
    if (next.length > MAX_LOG) {
      base += next.length - MAX_LOG;
      next = next.slice(next.length - MAX_LOG);
    }
    return { log: { epoch, base, lines: next, pending } };
  });
}

// ---- helpers ----

/** The views the URL names: `#monitor`, `#settings[/section]`. */
function fromHash() {
  const [page, section] = location.hash.slice(1).split("/");
  return { monitor: page === "monitor", settings: page === "settings", settingsSection: section || "appearance" };
}

export function setView(partial: Partial<Store>) {
  set(partial);
  if (partial.monitor !== undefined || partial.settings !== undefined || partial.settingsSection !== undefined) {
    const { monitor, settings, settingsSection } = get();
    const hash = settings ? `#settings/${settingsSection}` : monitor ? "#monitor" : "";
    if (location.hash !== hash) history.replaceState(null, "", `${location.pathname}${location.search}${hash}`);
  }
}

window.addEventListener("hashchange", () => {
  const { monitor, ...rest } = fromHash();
  // Settings open above the monitor: it stays.
  set(rest.settings ? rest : { monitor, ...rest });
});

export function focusNode(key: string | null, reveal = false) {
  set((state) => ({ focused: key, reveal: reveal ? state.reveal + 1 : state.reveal }));
}

/** Focus a test by index, open its details and scroll it into view. */
export function revealTest(test: number) {
  const project = get().project;
  if (!project) return;
  const id = project.tests[test]?.id;
  if (id === undefined) return;
  // Make sure every ancestor group is expanded.
  const node = project.nodes.find((n) => n.kind === "test" && n.tests[0] === test);
  if (!node) return;
  const s = get().s;
  if (s) {
    const expanded = new Set(s.tree.expanded);
    for (const [index, group] of project.nodes.entries()) {
      if (group.kind !== "test" && group.tests.includes(test) && !expanded.has(index)) {
        command({ kind: "setExpanded", key: group.key, expanded: true });
      }
    }
  }
  set((state) => ({ focused: node.key, tab: "details", reveal: state.reveal + 1 }));
}

export type Role = "pass" | "fail" | "skip" | "running" | "idle";

/** Apply a non-full state message: whole sections replace, results and the
 * timeline arrive as increments. */
/** The checked runs that are still in the history: a deleted one cannot be
 * merged, and has no box left to uncheck. */
function keptMarks(marks: string[], s: Sections) {
  const kept = marks.filter((id) => s.history.entries.some((entry) => entry.id === id));
  return kept.length === marks.length ? marks : kept;
}

function merge(
  current: Sections,
  incoming: Partial<Sections> & { resultsPatch?: ResultsPatch },
): Sections {
  const { resultsPatch, timeline, ...sections } = incoming;
  const next: Sections = { ...current, ...sections };
  if (resultsPatch) {
    const results = { ...current.results, ...resultsPatch.set };
    for (const test of resultsPatch.remove) delete results[test];
    next.results = results;
  }
  if (timeline) {
    const have = current.timeline;
    if (timeline.from === 0 || timeline.run !== have.run) next.timeline = timeline;
    else if (timeline.from <= have.events.length) {
      // Idempotent: a repeated range replaces what it covers.
      next.timeline = {
        run: timeline.run,
        from: 0,
        events: [...have.events.slice(0, timeline.from), ...timeline.events],
      };
    }
  }
  return next;
}

export function testRole(s: Sections | null, test: number): Role {
  if (!s) return "idle";
  if (s.statuses.running === test && s.run.active) return "running";
  switch (s.statuses.codes[test]) {
    case "P":
      return "pass";
    case "F":
      return "fail";
    case "S":
      return "skip";
    default:
      return "idle";
  }
}

/** A group's role: running > fail > idle (any test without status) > pass > skip. */
export function groupRole(s: Sections | null, tests: number[]): Role {
  if (!s || tests.length === 0) return "idle";
  let fail = false;
  let idle = false;
  let pass = false;
  for (const test of tests) {
    const role = testRole(s, test);
    if (role === "running") return "running";
    if (role === "fail") fail = true;
    else if (role === "idle") idle = true;
    else if (role === "pass") pass = true;
  }
  if (fail) return "fail";
  if (idle) return "idle";
  return pass ? "pass" : "skip";
}

export function plural(count: number, word: string, many = `${word}s`) {
  return `${count} ${count === 1 ? word : many}`;
}

export function duration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined) return "—";
  if (ms < 1000) return `${ms} ms`;
  const seconds = ms / 1000;
  if (seconds < 60) return `${seconds.toFixed(seconds < 10 ? 2 : 1)} s`;
  const minutes = Math.floor(seconds / 60);
  const rest = Math.round(seconds % 60);
  if (minutes < 60) return `${minutes}m ${rest.toString().padStart(2, "0")}s`;
  return `${Math.floor(minutes / 60)}h ${(minutes % 60).toString().padStart(2, "0")}m`;
}

export function timestamp(ms: number | null | undefined): string {
  if (!ms) return "—";
  const d = new Date(ms);
  const p = (n: number) => n.toString().padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${timeOfDay(d, true)}`;
}

export function ago(ms: number | null | undefined, now = Date.now()): string {
  if (!ms) return "";
  const seconds = Math.max(0, Math.round((now - ms) / 1000));
  if (seconds < 45) return "just now";
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  return `${Math.round(hours / 24)} d ago`;
}

/** Whole seconds, for clocks that tick (no jittering decimals). */
export function coarse(ms: number): string {
  const seconds = Math.floor(ms / 1000);
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ${(seconds % 60).toString().padStart(2, "0")}s`;
  return `${Math.floor(minutes / 60)}h ${(minutes % 60).toString().padStart(2, "0")}m`;
}

/** The time of day, as the user reads it: `14:05`, or `2:05 pm`. */
function timeOfDay(d: Date, seconds: boolean) {
  const p = (n: number) => n.toString().padStart(2, "0");
  const rest = `${p(d.getMinutes())}${seconds ? `:${p(d.getSeconds())}` : ""}`;
  if (usePrefs.getState().timeFormat === "24h") return `${p(d.getHours())}:${rest}`;
  return `${d.getHours() % 12 || 12}:${rest} ${d.getHours() < 12 ? "am" : "pm"}`;
}

/** `HH:MM` local time, with the day when it is not today. */
export function clock(ms: number, seconds = false): string {
  const d = new Date(ms);
  const time = timeOfDay(d, seconds);
  const today = new Date();
  if (d.toDateString() === today.toDateString()) return time;
  return `${d.toLocaleDateString(undefined, { weekday: "short" })} ${time}`;
}
