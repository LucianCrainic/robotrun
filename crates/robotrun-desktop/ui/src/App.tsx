import { useEffect, useState } from "react";
import { Loader2 } from "lucide-react";
import { Logo } from "./components/Logo";
import { command, setView, useStore } from "./store";
import { applyTheme, findTheme, setPrefs, usePrefs, useSystemDark } from "./prefs";
import { TitleBar } from "./components/TitleBar";
import { Toolbar } from "./components/Toolbar";
import { StatusBar } from "./components/StatusBar";
import { Sheets } from "./components/Sheets";
import { Toasts } from "./components/Toasts";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { Monitor } from "./components/Monitor";
import { Workspace } from "./components/Workspace";
import { Settings, useThemeDraft } from "./components/Settings";
import { Welcome } from "./components/Suites";
import { appName, useBuild } from "./build";

/** Apply the theme of the current mode ("system" follows the OS live); a
 * theme being edited in Settings shows instead while it is edited. */
function useTheme() {
  const mode = usePrefs((p) => p.mode);
  const light = usePrefs((p) => p.lightTheme);
  const dark = usePrefs((p) => p.darkTheme);
  const custom = usePrefs((p) => p.customThemes);
  const reduceMotion = usePrefs((p) => p.reduceMotion);
  const codeSize = usePrefs((p) => p.codeSize);
  const draft = useThemeDraft((d) => d.draft);
  const systemDark = useSystemDark();
  const kind = mode === "system" ? (systemDark ? "dark" : "light") : mode;
  useEffect(() => {
    applyTheme(draft ?? findTheme(kind === "dark" ? dark : light, kind, { customThemes: custom }));
  }, [kind, light, dark, custom, draft]);
  useEffect(() => {
    const root = document.documentElement;
    root.toggleAttribute("data-reduce-motion", reduceMotion);
    root.style.setProperty("--code-size", `${codeSize}px`);
  }, [reduceMotion, codeSize]);
}

/** The browser tab's title follows the run, so a long run can be watched
 * from another tab. */
function useDocumentTitle() {
  const name = appName(useBuild());
  const title = useStore((state) => {
    const { project, s } = state;
    if (!project || !s || !state.configured) return name;
    const run = s.run;
    const done = run.passed + run.failed + run.skipped;
    const failed = run.failed > 0 ? ` · ${run.failed} failed` : "";
    if (run.phase === "launching") return `Starting… — ${project.name}`;
    if (run.active) {
      const pct = run.planned > 0 ? Math.floor((done / run.planned) * 100) : 0;
      return `▶ ${pct}%${failed} — ${project.name}`;
    }
    switch (run.verdict) {
      case "passed":
        return `✓ Passed — ${project.name}`;
      case "failed":
        return `✗ ${run.failed} failed — ${project.name}`;
      case "cancelled":
        return `■ Cancelled — ${project.name}`;
      case "error":
        return `! Error — ${project.name}`;
      default:
        return `${project.name} — ${name}`;
    }
  });
  useEffect(() => {
    document.title = title;
  }, [title]);
}

function useWindowWidth() {
  const [width, setWidth] = useState(window.innerWidth);
  useEffect(() => {
    const resize = () => setWidth(window.innerWidth);
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, []);
  return width;
}

/** Whether a key press goes to a text field (single-letter shortcuts skip it). */
function typing(event: KeyboardEvent) {
  const target = event.target as HTMLElement | null;
  return !!target && (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName));
}

/** Global shortcuts, as the desktop GUI binds them. */
function useShortcuts() {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      const { s } = useStore.getState();
      if (mod && event.key === ",") {
        event.preventDefault();
        setView({ settings: !useStore.getState().settings });
        return;
      }
      if (!mod && !event.altKey && event.key === "?" && !typing(event) && !useStore.getState().monitor) {
        setView({ settings: true, settingsSection: "shortcuts" });
        return;
      }
      // Without a test suite only the welcome page and settings show.
      if (!s || !useStore.getState().configured) return;
      if (mod && event.key === "Enter" && event.shiftKey) {
        event.preventDefault();
        const pane = usePrefs.getState().pane;
        setPrefs({ pane: pane === "split" ? "tall" : pane === "tall" ? "full" : "split" });
      } else if (mod && event.shiftKey && event.key.toLowerCase() === "a") {
        event.preventDefault();
        if (!s.run.active && !s.dialogs.review) command({ kind: "reviewProject" });
      } else if (mod && event.key === "Enter") {
        event.preventDefault();
        if (s.dialogs.review?.ok) command({ kind: "confirmRun" });
        else if (!s.run.active && !s.dialogs.review) command({ kind: "reviewSelection" });
      } else if (mod && event.key === ".") {
        event.preventDefault();
        if (s.run.active) command({ kind: "requestCancel" });
      } else if (event.altKey && !mod && event.code === "KeyR") {
        // ⌥R: ⌘R stays the browser's reload.
        event.preventDefault();
        if (!s.run.active && !s.run.refreshing) command({ kind: "refresh" });
      } else if (!mod && !event.altKey && event.key.toLowerCase() === "m" && !typing(event) && !useStore.getState().settings) {
        setView({ monitor: !useStore.getState().monitor });
      } else if (mod && event.key.toLowerCase() === "k") {
        event.preventDefault();
        document.getElementById("search-input")?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}

export function App() {
  useTheme();
  useShortcuts();
  useDocumentTitle();
  const ready = useStore((s) => s.project !== null && s.s !== null);
  const connected = useStore((s) => s.connected);
  const everConnected = useStore((s) => s.everConnected);
  const monitor = useStore((s) => s.monitor);
  const settings = useStore((s) => s.settings);
  const configured = useStore((s) => s.configured);
  const width = useWindowWidth();

  if (!ready || !connected) {
    return (
      <div className="disconnected">
        <div className="empty">
          <div className="brand-mark" style={{ width: 44, height: 44, borderRadius: 11 }}>
            <Logo scale={2} />
          </div>
          <strong>{everConnected ? "Reconnecting to RobotRun…" : "Connecting to RobotRun…"}</strong>
          <span>
            <Loader2 size={14} className="spin" style={{ verticalAlign: -2, marginRight: 6 }} />
            {everConnected
              ? "The server stopped or restarted; this page reconnects on its own."
              : "Waiting for robotrun-web."}
          </span>
        </div>
      </div>
    );
  }

  if (settings && !configured) {
    return (
      <ErrorBoundary name="settings">
        <Settings />
        <Toasts />
      </ErrorBoundary>
    );
  }

  if (!configured) {
    return (
      <ErrorBoundary name="welcome">
        <Welcome />
      </ErrorBoundary>
    );
  }

  if (monitor) {
    return (
      <ErrorBoundary name="monitor">
        <Monitor />
        <Toasts />
      </ErrorBoundary>
    );
  }

  if (settings) {
    return (
      <ErrorBoundary name="settings">
        <Settings />
        <Toasts />
      </ErrorBoundary>
    );
  }

  return (
    <div className="app">
      <TitleBar />
      <Toolbar />
      <Workspace narrow={width < 1100} />
      <StatusBar />
      <Sheets />
      <Toasts />
    </div>
  );
}
