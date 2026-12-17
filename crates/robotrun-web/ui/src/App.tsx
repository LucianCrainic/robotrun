import { useEffect, useState } from "react";
import { Bot, Loader2 } from "lucide-react";
import { command, persist, setView, useStore } from "./store";
import { TitleBar } from "./components/TitleBar";
import { Toolbar } from "./components/Toolbar";
import { Explorer } from "./components/Explorer";
import { Dashboard } from "./components/Dashboard";
import { Tabs } from "./components/Tabs";
import { Failures } from "./components/Failures";
import { StatusBar } from "./components/StatusBar";
import { Sheets } from "./components/Sheets";
import { Toasts } from "./components/Toasts";
import { Gutter } from "./components/Gutter";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { Monitor } from "./components/Monitor";

/** Resolve "system" from the OS and follow it live. */
function useTheme() {
  const theme = useStore((s) => s.theme);
  const [systemDark, setSystemDark] = useState(
    () => window.matchMedia("(prefers-color-scheme: dark)").matches,
  );
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const change = () => setSystemDark(media.matches);
    media.addEventListener("change", change);
    return () => media.removeEventListener("change", change);
  }, []);
  const resolved = theme === "system" ? (systemDark ? "dark" : "light") : theme;
  useEffect(() => {
    document.documentElement.dataset.theme = resolved;
  }, [resolved]);
}

/** The browser tab's title follows the run, so a long run can be watched
 * from another tab. */
function useDocumentTitle() {
  const title = useStore((state) => {
    const { project, s } = state;
    if (!project || !s) return "RobotRun";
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
        return `${project.name} — RobotRun`;
    }
  });
  useEffect(() => {
    document.title = title;
  }, [title]);
}

/** A size kept across reloads, clamped to `[min, max]`. */
function useSize(key: string, initial: number, min: number, max: number) {
  const [size, setSize] = useState(() => {
    const saved = Number(localStorage.getItem(`robotrun.size.${key}`));
    return saved >= min && saved <= max ? saved : initial;
  });
  const update = (next: number) => {
    const clamped = Math.min(max, Math.max(min, next));
    setSize(clamped);
    persist(`size.${key}`, clamped);
  };
  return [size, update] as const;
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
      const { s, pane } = useStore.getState();
      if (!s) return;
      if (mod && event.key === "Enter" && event.shiftKey) {
        event.preventDefault();
        const next = pane === "split" ? "tall" : pane === "tall" ? "full" : "split";
        persist("pane", next);
        setView({ pane: next });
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
      } else if (!mod && !event.altKey && event.key.toLowerCase() === "m" && !typing(event)) {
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
  const pane = useStore((s) => s.pane);
  const monitor = useStore((s) => s.monitor);
  const [explorer, setExplorer] = useSize("explorer", 380, 260, 720);
  const [failures, setFailures] = useSize("failures", 320, 220, 640);
  const [dashboard, setDashboard] = useSize("dashboard", 470, 120, 1400);
  const width = useWindowWidth();

  if (!ready || !connected) {
    return (
      <div className="disconnected">
        <div className="empty">
          <div className="brand-mark" style={{ width: 40, height: 40, borderRadius: 10 }}>
            <Bot size={22} />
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

  if (monitor) {
    return (
      <ErrorBoundary name="monitor">
        <Monitor />
        <Toasts />
      </ErrorBoundary>
    );
  }

  const full = pane === "full";
  // Narrow windows: the failures feed folds away and the explorer shrinks.
  const narrow = width < 1100;
  const explorerWidth = Math.min(explorer, Math.max(240, width * 0.3));
  return (
    <div className="app">
      <TitleBar />
      <Toolbar />
      <div className="columns">
        {!full && (
          <>
            <div className="column" style={{ width: explorerWidth }}>
              <ErrorBoundary name="explorer"><Explorer /></ErrorBoundary>
            </div>
            <Gutter onDrag={(dx) => setExplorer(explorer + dx)} />
          </>
        )}
        <div className="column center">
          {pane === "split" && (
            <>
              <div className="column" style={{ height: dashboard, flex: "none" }}>
                <ErrorBoundary name="dashboard"><Dashboard /></ErrorBoundary>
              </div>
              <Gutter horizontal onDrag={(dy) => setDashboard(dashboard + dy)} />
            </>
          )}
          <ErrorBoundary name="tab pane"><Tabs /></ErrorBoundary>
        </div>
        {!full && !narrow && (
          <>
            <Gutter onDrag={(dx) => setFailures(failures - dx)} />
            <div className="column" style={{ width: failures }}>
              <ErrorBoundary name="failures feed"><Failures /></ErrorBoundary>
            </div>
          </>
        )}
      </div>
      <StatusBar />
      <Sheets />
      <Toasts />
    </div>
  );
}
