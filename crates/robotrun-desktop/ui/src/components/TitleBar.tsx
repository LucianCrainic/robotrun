import { useRef, useState } from "react";
import {
  ChevronsUpDown,
  CircleCheck,
  Expand,
  FolderOpen,
  Plus,
  Eye,
  EyeOff,
  LayoutDashboard,
  Loader2,
  Minimize,
  Monitor,
  MonitorPlay,
  Moon,
  Package,
  RotateCcw,
  Settings,
  Settings2,
  Sun,
  TriangleAlert,
} from "lucide-react";
import { phase } from "../derive";
import { Logo } from "./Logo";
import { send, setView, useStore } from "../store";
import { DEFAULT_LAYOUT, PANE_NAMES, PANES, setPrefs, type ThemePref, usePrefs } from "../prefs";
import { Menu } from "./Menu";
import { DOCK_ICONS, DOCK_NAMES, setPaneHidden } from "./Workspace";
import { openSuite } from "./Suites";
import { keyLabel } from "../keys";
import { toggleFullscreen, useFullscreen } from "../desktop";
import { NotificationCenter } from "./Notifications";

/** `/work/.env/bin/python` → `.env`; a bare program stays as it is. */
function pythonLabel(program: string) {
  const parts = program.split(/[\\/]/);
  const bin = parts.length - 2;
  return bin > 0 && (parts[bin] === "bin" || parts[bin] === "Scripts") ? parts[bin - 1] : parts[parts.length - 1];
}

export function TitleBar() {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const theme = usePrefs((p) => p.mode);
  const opening = useStore((s) => s.opening);
  const profiles = useStore((s) => s.profiles);
  const open = profiles?.list.find((p) => p.open);
  const { role, text } = phase(s);
  const done = s.run.passed + s.run.failed + s.run.skipped;
  const env = s.environments;
  const envLabel =
    env.current.kind === "environment"
      ? `${env.current.name ?? "python"}${env.current.robot ? ` · Robot ${env.current.robot}` : ""}`
      : env.current.kind === "command"
        ? `${env.current.python ? pythonLabel(env.current.program) : env.current.program} · ${env.current.reason}`
        : "Resolving…";

  return (
    <div className="titlebar">
      <div className="brand">
        <div className="brand-mark">
          <Logo />
        </div>
        RobotRun
      </div>
      <span className="slash">/</span>
      <SuiteSwitcher label={opening ? `Opening ${opening}…` : (open?.name ?? project.name)} busy={!!opening} root={project.root} />
      <button
        className={`chip ${env.warning && env.current.kind === "command" ? "warn" : ""}`}
        title={
          env.warning
            ? `${env.warning}\n\nClick to pick a Python environment`
            : "The Python environment runs use · click to change"
        }
        onClick={() => setView({ envPicker: true })}
      >
        {env.warning && env.current.kind === "command" ? <TriangleAlert size={12} /> : <Package size={12} />}
        {envLabel}
      </button>
      <div className="spacer" />
      <div className={`status-pill role-${role} role-bg`}>
        <span className={`dot sm role-dot ${s.run.active ? "pulse" : ""}`} />
        {text}
        {s.run.active && s.run.planned > 0 && (
          <span style={{ opacity: 0.8 }}>
            {done}/{s.run.planned}
          </span>
        )}
      </div>
      <button
        className="btn sm monitor-btn"
        title="Monitor mode: a live dashboard for long runs (M)"
        onClick={() => setView({ monitor: true })}
      >
        <MonitorPlay size={14} /> Monitor
      </button>
      <div className="segmented" role="radiogroup" aria-label="Theme">
        {(
          [
            ["system", Monitor, "Follow the system"],
            ["light", Sun, "Light"],
            ["dark", Moon, "Dark"],
          ] as [ThemePref, typeof Sun, string][]
        ).map(([value, Icon, label]) => (
          <button
            key={value}
            className={theme === value ? "on" : ""}
            title={label}
            aria-label={label}
            onClick={() => setPrefs({ mode: value })}
          >
            <Icon size={13} />
          </button>
        ))}
      </div>
      <NotificationCenter />
      <PanesButton />
      <FullscreenButton />
      <button className="icon-btn" title={`Settings (${keyLabel("mod+,")})`} aria-label="Settings" onClick={() => setView({ settings: true })}>
        <Settings size={16} />
      </button>
    </div>
  );
}

/** Full screen or a window, for the workspace and the monitor alike. */
function FullscreenButton() {
  const fullscreen = useFullscreen();
  const Icon = fullscreen ? Minimize : Expand;
  const label = fullscreen ? "Leave full screen" : "Full screen";
  return (
    <button className="icon-btn" title={`${label} (F)`} aria-label={label} onClick={() => void toggleFullscreen()}>
      <Icon size={16} />
    </button>
  );
}

/** The open test suite; its menu switches to another, adds or manages them. */
function SuiteSwitcher(props: { label: string; busy: boolean; root: string }) {
  const [open, setOpen] = useState(false);
  const anchor = useRef<HTMLButtonElement>(null);
  const profiles = useStore((s) => s.profiles);
  const active = useStore((s) => s.s!.run.active);
  const list = profiles?.list ?? [];
  return (
    <>
      <button
        ref={anchor}
        className={`profile-switch ${open ? "on" : ""}`}
        title={`${props.root}\nSwitch test suites`}
        aria-haspopup="menu"
        onClick={() => {
          send({ type: "profiles" });
          setOpen(!open);
        }}
      >
        {props.busy && <Loader2 size={14} className="spin" />}
        <span className="truncate" style={{ fontWeight: 600 }}>
          {props.label}
        </span>
        <ChevronsUpDown size={14} color="var(--subtle)" />
      </button>
      {open && (
        <Menu anchor={anchor} align="left" onClose={() => setOpen(false)}>
          <div className="menu-label">Test suites</div>
          {list.length === 0 && <div className="menu-note">No saved test suites yet.</div>}
          {list.map((p) => (
            <button
              key={p.name}
              role="menuitemradio"
              aria-checked={p.open}
              disabled={!!p.problem}
              title={p.problem ?? (active && !p.open ? "The run goes on; reopening this suite reconnects to it" : p.root)}
              onClick={() => {
                if (!p.open) openSuite(p);
                setOpen(false);
              }}
            >
              {p.open ? <CircleCheck size={14} color="var(--accent)" /> : <FolderOpen size={14} />}
              <span className="truncate" style={{ maxWidth: 220 }}>
                {p.name}
              </span>
              <span className="end hint truncate" style={{ maxWidth: 140 }}>
                {p.pythonLabel ?? "auto"}
              </span>
            </button>
          ))}
          <div className="menu-sep" />
          <button
            role="menuitem"
            onClick={() => {
              setOpen(false);
              setView({ suitesSheet: true, suitesSheetNew: true });
            }}
          >
            <Plus size={14} /> Add a test suite…
          </button>
          <button
            role="menuitem"
            onClick={() => {
              setOpen(false);
              setView({ suitesSheet: true, suitesSheetNew: false });
            }}
          >
            <Settings2 size={14} /> Manage test suites…
          </button>
        </Menu>
      )}
    </>
  );
}

/** Show or hide panes, reset the layout. */
function PanesButton() {
  const [open, setOpen] = useState(false);
  const anchor = useRef<HTMLButtonElement>(null);
  const layout = usePrefs((p) => p.layout);
  const pane = usePrefs((p) => p.pane);
  return (
    <>
      <button
        ref={anchor}
        className={`icon-btn ${open ? "on" : ""}`}
        title="Panes: show, hide and reset the layout"
        aria-label="Panes"
        aria-haspopup="menu"
        onClick={() => setOpen(!open)}
      >
        <LayoutDashboard size={16} />
      </button>
      {open && (
        <Menu anchor={anchor} onClose={() => setOpen(false)}>
          <div className="menu-label">Panes</div>
          {PANES.map((id) => {
            const hidden = layout.hidden.includes(id);
            const Icon = DOCK_ICONS[layout.dock[id]];
            return (
              <button key={id} role="menuitemcheckbox" aria-checked={!hidden} onClick={() => setPaneHidden(id, !hidden)}>
                {hidden ? <EyeOff size={14} /> : <Eye size={14} />}
                <span style={{ opacity: hidden ? 0.6 : 1 }}>{PANE_NAMES[id]}</span>
                <span className="end hint">
                  <Icon size={12} /> {DOCK_NAMES[layout.dock[id]]}
                </span>
              </button>
            );
          })}
          <div className="menu-sep" />
          {pane !== "split" && (
            <button role="menuitem" onClick={() => setPrefs({ pane: "split" })}>
              <Eye size={14} /> Leave focus mode
            </button>
          )}
          <button
            role="menuitem"
            onClick={() => setPrefs((p) => ({ layout: DEFAULT_LAYOUT, pane: "split", sizes: { ...p.sizes, left: 380, right: 320, top: 470, bottom: 300 } }))}
          >
            <RotateCcw size={14} /> Reset layout
          </button>
          <button role="menuitem" onClick={() => setView({ settings: true, settingsSection: "layout" })}>
            <Settings2 size={14} /> Layout settings…
          </button>
        </Menu>
      )}
    </>
  );
}
