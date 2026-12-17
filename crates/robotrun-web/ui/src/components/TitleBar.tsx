import { Bot, ChevronsUpDown, Loader2, Monitor, MonitorPlay, Moon, Package, Sun, TriangleAlert } from "lucide-react";
import { phase } from "../derive";
import { send, setTheme, setView, type ThemePref, useStore } from "../store";

/** `/work/.env/bin/python` → `.env`; a bare program stays as it is. */
function pythonLabel(program: string) {
  const parts = program.split(/[\\/]/);
  const bin = parts.length - 2;
  return bin > 0 && (parts[bin] === "bin" || parts[bin] === "Scripts") ? parts[bin - 1] : parts[parts.length - 1];
}

export function TitleBar() {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const theme = useStore((s) => s.theme);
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
          <Bot size={14} />
        </div>
        RobotRun
      </div>
      <span className="slash">/</span>
      <button
        className="profile-switch"
        title={`${project.root}\nClick to switch test suites`}
        onClick={() => {
          send({ type: "profiles" });
          setView({ suitesSheet: true });
        }}
      >
        {opening && <Loader2 size={14} className="spin" />}
        <span style={{ fontWeight: 600, overflow: "hidden", textOverflow: "ellipsis" }}>
          {opening ? `Opening ${opening}…` : (open?.name ?? project.name)}
        </span>
        <ChevronsUpDown size={14} color="var(--subtle)" />
      </button>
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
        title="Monitor mode: a full-screen live dashboard for long runs (M)"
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
            onClick={() => setTheme(value)}
          >
            <Icon size={13} />
          </button>
        ))}
      </div>
    </div>
  );
}
