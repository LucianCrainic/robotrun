import { useEffect, useState } from "react";
import { Loader2 } from "lucide-react";
import { Logo } from "./components/Logo";
import { command, frontDialog, reviewRun, setView, useStore } from "./store";
import { applyDisplay, applyTheme, findTheme, nextScale, setPrefs, usePrefs, useSystemDark } from "./prefs";
import { inDesktopApp, setInterfaceScale, toggleFullscreen } from "./desktop";
import { TitleBar } from "./components/TitleBar";
import { Toolbar } from "./components/Toolbar";
import { StatusBar } from "./components/StatusBar";
import { Sheets } from "./components/Sheets";
import { Toasts } from "./components/Toasts";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { Monitor } from "./components/Monitor";
import { Workspace } from "./components/Workspace";
import { Settings } from "./components/settings/Settings";
import { useThemeDraft } from "./components/settings/Themes";
import { Welcome } from "./components/Suites";
import { appName, useBuild } from "./build";
import { canResetResults } from "./derive";

/** Apply the theme of the current mode ("system" follows the OS live); a
 * theme being edited in Settings shows instead while it is edited. */
function useTheme() {
  const mode = usePrefs((p) => p.mode);
  const light = usePrefs((p) => p.lightTheme);
  const dark = usePrefs((p) => p.darkTheme);
  const custom = usePrefs((p) => p.customThemes);
  const uiScale = usePrefs((p) => p.uiScale);
  const { textSize, codeSize, uiFont, codeFont, motion, density } = usePrefs();
  const draft = useThemeDraft((d) => d.draft);
  const systemDark = useSystemDark();
  const kind = mode === "system" ? (systemDark ? "dark" : "light") : mode;
  useEffect(() => {
    applyTheme(draft ?? findTheme(kind === "dark" ? dark : light, kind, { customThemes: custom }));
  }, [kind, light, dark, custom, draft]);
  useEffect(() => {
    const display = () => applyDisplay({ textSize, codeSize, uiFont, codeFont, motion, density });
    display();
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    media.addEventListener("change", display);
    return () => media.removeEventListener("change", display);
  }, [textSize, codeSize, uiFont, codeFont, motion, density]);
  useEffect(() => {
    setInterfaceScale(uiScale).catch(() => {});
  }, [uiScale]);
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
        // Open, the pane closes itself: it may have a theme to save first.
        if (!useStore.getState().settings) setView({ settings: true });
        return;
      }
      // The desktop app's zoom keys change the interface size; a browser
      // tab keeps the browser's own zoom.
      if (mod && !event.altKey && inDesktopApp() && ["=", "+", "-", "0"].includes(event.key)) {
        event.preventDefault();
        const scale = usePrefs.getState().uiScale;
        setPrefs({ uiScale: event.key === "0" ? 100 : nextScale(scale, event.key === "-" ? -1 : 1) });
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
      } else if (useStore.getState().settings) {
        // The settings pane is in front: no key reaches the workspace.
      } else if (mod && event.key === "Enter") {
        event.preventDefault();
        const front = frontDialog(useStore.getState());
        // Only the review in front is confirmed, never one behind another dialog.
        if (front === "review" && s.dialogs.review?.ok) command({ kind: "confirmRun" });
        else if (!front && !s.run.active) reviewRun({ kind: "reviewSelection" });
      } else if (mod && event.key === ".") {
        event.preventDefault();
        if (s.run.active) command({ kind: "requestCancel" });
      } else if (frontDialog(useStore.getState())) {
        // A dialog is in front: no other key reaches the workspace.
      } else if (mod && event.shiftKey && event.key.toLowerCase() === "a") {
        event.preventDefault();
        if (!s.run.active) reviewRun({ kind: "reviewProject" });
      } else if (event.altKey && !mod && event.code === "KeyX") {
        // ⌥X, as the TUI's X: by key code, since ⌥X types a character on macOS.
        event.preventDefault();
        if (canResetResults(s)) command({ kind: "resetResults" });
      } else if (event.altKey && !mod && event.code === "KeyR") {
        // ⌥R: ⌘R stays the browser's reload.
        event.preventDefault();
        if (!s.run.active && !s.run.refreshing) command({ kind: "refresh" });
      } else if (!mod && !event.altKey && event.key.toLowerCase() === "m" && !typing(event)) {
        setView({ monitor: !useStore.getState().monitor });
      } else if (!mod && !event.altKey && event.key.toLowerCase() === "f" && !typing(event) && !event.defaultPrevented && !event.repeat) {
        void toggleFullscreen();
      } else if (mod && event.key.toLowerCase() === "k") {
        event.preventDefault();
        document.getElementById("search-input")?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}

/** Covers the window while there is no server to talk to. */
function Disconnected({ again }: { again: boolean }) {
  // The focus returns to where it was, e.g. the field being typed in.
  useEffect(() => {
    const focused = document.activeElement as HTMLElement | null;
    return () => focused?.focus();
  }, []);
  return (
    <div className="disconnected" role="status">
      <div className="empty">
        <div className="brand-mark" style={{ width: 44, height: 44, borderRadius: 11 }}>
          <Logo scale={2} />
        </div>
        <strong>{again ? "Reconnecting to RobotRun…" : "Connecting to RobotRun…"}</strong>
        <span>
          <Loader2 size={14} className="spin" style={{ verticalAlign: -2, marginRight: 6 }} />
          {again ? "The server stopped or restarted; this page reconnects on its own." : "Waiting for robotrun-web."}
        </span>
      </div>
    </div>
  );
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
  // Every clock is formatted as it renders: a change of format renders them all.
  usePrefs((p) => p.timeFormat);

  if (!ready) return <Disconnected again={everConnected} />;

  const page = !configured ? (
    <ErrorBoundary name="welcome">
      <Welcome />
    </ErrorBoundary>
  ) : (
    <>
      {monitor ? (
        <ErrorBoundary name="monitor">
          <Monitor />
        </ErrorBoundary>
      ) : (
        <div className="app">
          <TitleBar />
          <Toolbar />
          <Workspace narrow={width < 1100} />
          <StatusBar />
        </div>
      )}
      {/* Above both: their shortcuts open dialogs in the monitor too. */}
      <Sheets />
    </>
  );
  return (
    <>
      {/* Without a connection the page stays, covered, so typed text is still
          there on reconnect. */}
      <div style={{ display: "contents" }} inert={!connected}>
        {/* Behind the settings pane the page stays in view, but out of reach. */}
        <div className="page" inert={settings}>
          {page}
        </div>
        {settings && (
          <ErrorBoundary name="settings">
            <Settings />
          </ErrorBoundary>
        )}
      </div>
      {!connected && <Disconnected again />}
      <Toasts />
    </>
  );
}
