import { create } from "zustand";
import type {
  ClientMessage,
  Command,
  ProfileView,
  ProjectView,
  ResultsPatch,
  Sections,
  ServerMessage,
  SourceView,
  SuiteEnvironment,
} from "./protocol";

export type Tab = "details" | "console" | "results" | "history" | "log";
export type PaneSize = "split" | "tall" | "full";
export type MapView = "family" | "whole";
export type ThemePref = "system" | "light" | "dark";

export interface Toast {
  id: number;
  text: string;
  error: boolean;
  at: number;
}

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
  s: Sections | null;
  seq: number;
  log: LogState;
  toasts: Toast[];
  /** The newest notice, shown in the status bar. */
  notice: { text: string; error: boolean } | null;
  sources: Record<number, SourceView | null>;
  profiles: { last: string | null; list: ProfileView[] } | null;
  profilesError: string | null;
  suiteEnvironments: { path: string; list: SuiteEnvironment[] } | null;
  opening: string | null;

  // View state: the browser's own, never sent to the session.
  focused: string | null;
  tab: Tab;
  pane: PaneSize;
  mapView: MapView;
  runMarks: string[];
  theme: ThemePref;
  envPicker: boolean;
  /** Monitor mode (the wall dashboard); mirrored in the URL as `#monitor`. */
  monitor: boolean;
  suitesSheet: boolean;
  /** Bumped to ask the explorer to scroll the focused row into view. */
  reveal: number;
}

export const saved = <T,>(key: string, fallback: T): T => {
  try {
    const value = localStorage.getItem(`robotrun.${key}`);
    return value === null ? fallback : (JSON.parse(value) as T);
  } catch {
    return fallback;
  }
};
export const persist = (key: string, value: unknown) => {
  try {
    localStorage.setItem(`robotrun.${key}`, JSON.stringify(value));
  } catch {
    /* private mode */
  }
};

export const useStore = create<Store>(() => ({
  connected: false,
  everConnected: false,
  projectVersion: 0,
  project: null,
  s: null,
  seq: -1,
  log: { epoch: -1, base: 0, lines: [], pending: null },
  toasts: [],
  notice: null,
  sources: {},
  profiles: null,
  profilesError: null,
  suiteEnvironments: null,
  opening: null,
  focused: null,
  tab: "details",
  pane: saved<PaneSize>("pane", "split"),
  mapView: saved<MapView>("mapView", "family"),
  runMarks: [],
  theme: saved<ThemePref>("theme", "system"),
  envPicker: false,
  monitor: location.hash === "#monitor",
  suitesSheet: false,
  reveal: 0,
}));

const set = useStore.setState;
const get = useStore.getState;

let toastId = 0;
export function toast(text: string, error = false) {
  const id = ++toastId;
  set((state) => ({
    // The same text again replaces the older toast instead of stacking.
    toasts: [...state.toasts.filter((t) => t.text !== text).slice(-3), { id, text, error, at: Date.now() }],
    notice: { text, error },
  }));
  if (!error) setTimeout(() => dismissToast(id), 4000);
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
  };
  ws.onmessage = (event) => receive(JSON.parse(event.data as string) as ServerMessage);
  ws.onclose = () => {
    if (socket !== ws) return;
    socket = null;
    pendingProject = null;
    set({ connected: false, seq: -1 });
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
          set({ s: message.sections as Sections, seq: message.seq });
          break;
        }
        const changed = next.version !== state.projectVersion;
        set({
          project: next.project,
          projectVersion: next.version,
          sources: {},
          s: message.sections as Sections,
          seq: message.seq,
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
        set({ s: merge(state.s, message.sections), seq: message.seq });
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
    case "suiteEnvironments":
      set({ suiteEnvironments: { path: message.path, list: message.list } });
      break;
    case "opening":
      set({ opening: message.name });
      break;
    case "runStarted":
      set({ tab: "console", runMarks: [] });
      break;
    case "runEnded":
      set((state) => ({ tab: state.tab === "console" ? "results" : state.tab }));
      break;
    case "showOutput":
      set({ tab: "console" });
      break;
    case "promptEnvironment":
      set({ envPicker: true });
      break;
    case "resync":
      socket?.close();
      break;
  }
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

export function setView(partial: Partial<Store>) {
  set(partial);
  if (partial.monitor !== undefined) {
    const hash = partial.monitor ? "#monitor" : "";
    if (location.hash !== hash) history.replaceState(null, "", `${location.pathname}${location.search}${hash}`);
  }
  if (partial.mapView) persist("mapView", partial.mapView);
}

window.addEventListener("hashchange", () => set({ monitor: location.hash === "#monitor" }));

export function setTheme(theme: ThemePref) {
  persist("theme", theme);
  set({ theme });
}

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
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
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

/** `HH:MM` local time, with the day when it is not today. */
export function clock(ms: number, seconds = false): string {
  const d = new Date(ms);
  const p = (n: number) => n.toString().padStart(2, "0");
  const time = `${p(d.getHours())}:${p(d.getMinutes())}${seconds ? `:${p(d.getSeconds())}` : ""}`;
  const today = new Date();
  if (d.toDateString() === today.toDateString()) return time;
  return `${d.toLocaleDateString(undefined, { weekday: "short" })} ${time}`;
}
