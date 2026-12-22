// Test suites: a named suite folder and the Python environment that runs it
// (`gui-profiles.toml` on the server). The welcome page, the suites sheet and
// the title bar's switcher all use these parts.
import { useEffect, useState } from "react";
import { CircleCheck, FolderOpen, Loader2, Package, Pencil, Play, Plus, Settings, Trash2, TriangleAlert } from "lucide-react";
import type { ProfileView } from "../protocol";
import { pickPath, saveSuite, send, setView, useStore } from "../store";
import { Logo } from "./Logo";
import { BuildBadge } from "./BuildBadge";

/** The last folder of a path: `/work/api-tests/` → `api-tests`. */
function baseName(path: string) {
  const parts = path.trim().replace(/[\\/]+$/, "").split(/[\\/]/);
  return parts[parts.length - 1] ?? "";
}

/** Open a saved suite with its interpreter. */
export function openSuite(profile: ProfileView) {
  send({ type: "openProject", path: profile.root, python: profile.python });
}

/** The suite form: name, folder and Python environment. `editing` is the
 * saved suite being changed, else a new one (optionally pre-filled). */
export function SuiteForm(props: {
  editing: ProfileView | null;
  initial?: { name?: string; root?: string };
  onDone: () => void;
  /** Called after "Save and open". */
  onOpened?: () => void;
  autoFocus?: boolean;
  cancelLabel?: string;
}) {
  const existing = props.editing;
  const canPick = useStore((s) => s.canPick);
  const active = useStore((s) => s.s?.run.active ?? false);
  const [name, setName] = useState(existing?.name ?? props.initial?.name ?? "");
  const [named, setNamed] = useState(!!(existing?.name ?? props.initial?.name));
  const [root, setRoot] = useState(existing?.root ?? props.initial?.root ?? "");
  const [python, setPython] = useState<string>(existing?.python ?? "");
  const found = useStore((s) => s.suiteEnvironments);
  useEffect(() => {
    if (!root.trim()) return;
    const id = setTimeout(() => send({ type: "discoverEnvironments", path: root.trim() }), 300);
    return () => clearTimeout(id);
  }, [root]);
  const changeRoot = (value: string) => {
    setRoot(value);
    // The name follows the folder until it is typed.
    if (!named) setName(baseName(value));
  };
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // What was typed stays until it is saved.
  const save = async (open: boolean) => {
    setSaving(true);
    const problem = await saveSuite(existing?.name ?? null, {
      name: name.trim(),
      root: root.trim(),
      ...(python ? { python } : {}),
    });
    setSaving(false);
    setError(problem);
    if (problem) return;
    if (open) {
      send({ type: "openProject", path: root.trim(), python: python || null });
      props.onOpened?.();
    } else {
      props.onDone();
    }
  };
  const browseRoot = async () => {
    const picked = await pickPath(true, "Choose the folder of a Robot Framework test suite", root || null);
    if (picked) changeRoot(picked);
  };
  const browsePython = async (directory: boolean) => {
    const picked = await pickPath(
      directory,
      directory ? "Choose a virtual environment folder" : "Choose a Python interpreter",
      python || root || null,
    );
    if (picked) setPython(picked);
  };
  const envs = found && found.path === root.trim() ? found.list : [];
  const custom = python !== "" && !envs.some((e) => e.interpreter === python);
  const ready = !!name.trim() && !!root.trim() && !saving;
  return (
    <div className="suite-form">
      <div className="form-row">
        <label htmlFor="suite-root">Suite folder</label>
        <div className="field-row">
          <div className="field">
            <FolderOpen size={14} />
            <input
              id="suite-root"
              value={root}
              autoFocus={props.autoFocus && !existing}
              spellCheck={false}
              placeholder="/path/to/robot/tests or ~/project/tests"
              onChange={(e) => changeRoot(e.target.value)}
            />
          </div>
          {canPick && (
            <button className="btn" type="button" onClick={browseRoot}>
              Browse…
            </button>
          )}
        </div>
        <div className="hint">A folder of .robot files (or one suite file). Its subfolders are discovered too.</div>
      </div>
      <div className="form-row">
        <label htmlFor="suite-name">Name</label>
        <div className="field">
          <input
            id="suite-name"
            value={name}
            autoFocus={props.autoFocus && !!existing}
            placeholder="e.g. API tests"
            onChange={(e) => {
              setName(e.target.value);
              setNamed(true);
            }}
          />
        </div>
      </div>
      <div className="form-row">
        <label>Python environment</label>
        <div className="hint">The virtual environment whose Robot Framework runs this suite.</div>
        <div className="env-options">
          <button type="button" className={`option ${python === "" ? "on" : ""}`} onClick={() => setPython("")}>
            <Package size={15} color="var(--subtle)" />
            <div className="main">
              <div>Auto-detect</div>
              <div className="sub">The project's own .venv, the active shell, pyenv, Poetry… ([environments])</div>
            </div>
            {python === "" && <CircleCheck size={15} color="var(--accent)" />}
          </button>
          {envs.map((env) => (
            <button
              type="button"
              key={env.interpreter}
              className={`option ${python === env.interpreter ? "on" : ""}`}
              onClick={() => setPython(env.interpreter)}
            >
              <Package size={15} color="var(--subtle)" />
              <div className="main">
                <div>
                  {env.name} <span style={{ color: "var(--subtle)" }}>· {env.source}</span>
                </div>
                <div className="sub mono">{env.interpreter}</div>
              </div>
              {python === env.interpreter && <CircleCheck size={15} color="var(--accent)" />}
            </button>
          ))}
        </div>
        <div className="field-row">
          <div className={`field ${custom ? "on" : ""}`}>
            <Package size={14} />
            <input
              spellCheck={false}
              placeholder="Another venv folder or Python interpreter"
              value={custom ? python : ""}
              onChange={(e) => setPython(e.target.value)}
            />
          </div>
          {canPick && (
            <>
              <button className="btn" type="button" title="Choose a virtual environment folder" onClick={() => browsePython(true)}>
                Venv…
              </button>
              <button className="btn" type="button" title="Choose a Python interpreter file" onClick={() => browsePython(false)}>
                Python…
              </button>
            </>
          )}
        </div>
      </div>
      {error && (
        <div className="failure" role="alert">
          <div className="label">NOT SAVED</div>
          <pre>{error}</pre>
        </div>
      )}
      <div className="suite-form-actions">
        <button className="btn left" type="button" onClick={props.onDone}>
          {props.cancelLabel ?? "Back"}
        </button>
        <button className="btn" type="button" disabled={!ready} onClick={() => save(false)}>
          Save
        </button>
        <button
          className="btn primary"
          type="button"
          disabled={!ready}
          title={active ? "The run goes on; reopening its suite reconnects to it" : undefined}
          onClick={() => save(true)}
        >
          <Play size={13} /> Save and open
        </button>
      </div>
    </div>
  );
}

/** Saved suites with Open, Edit and Forget. */
export function SuiteList(props: { onEdit: (profile: ProfileView) => void; onOpen?: () => void }) {
  const profiles = useStore((s) => s.profiles);
  const error = useStore((s) => s.profilesError);
  const active = useStore((s) => s.s?.run.active ?? false);
  const configured = useStore((s) => s.configured);
  const [forget, setForget] = useState<string | null>(null);
  const list = profiles?.list ?? [];
  return (
    <div className="suite-list">
      {error && <span className="chip error">{error}</span>}
      {list.map((p) => (
        <div key={p.name} className={`option suite-row ${p.open && configured ? "on" : ""}`}>
          <span className={`dot ${p.problem ? "role-fail" : p.open && configured ? "role-running" : "role-idle"} role-dot`} />
          <div className="main">
            <div className="suite-row-name">
              <span className="truncate">{p.name}</span>
              {p.open && configured && <span className="badge role-running">OPEN</span>}
            </div>
            <div className="sub mono truncate" title={p.root}>
              {p.root}
            </div>
            <div className="sub truncate">
              <Package size={11} style={{ verticalAlign: -1 }} /> {p.pythonLabel ?? "Auto-detect"}
            </div>
            {p.problem && (
              <div className="sub" style={{ color: "var(--fail)" }}>
                <TriangleAlert size={11} style={{ verticalAlign: -1 }} /> {p.problem}
              </div>
            )}
          </div>
          {forget === p.name ? (
            <>
              <span className="sub">Forget it? Its files stay.</span>
              <button
                className="btn sm danger"
                onClick={() => {
                  send({ type: "removeProfile", name: p.name });
                  setForget(null);
                }}
              >
                Forget
              </button>
              <button className="btn sm" onClick={() => setForget(null)}>
                Keep
              </button>
            </>
          ) : (
            <>
              <button
                className="btn sm primary"
                disabled={!!p.problem}
                title={active ? "The run goes on; reopening its suite reconnects to it" : (p.problem ?? undefined)}
                onClick={() => {
                  openSuite(p);
                  props.onOpen?.();
                }}
              >
                {p.open && configured ? "Reopen" : "Open"}
              </button>
              <button className="icon-btn" title="Edit" aria-label={`Edit ${p.name}`} onClick={() => props.onEdit(p)}>
                <Pencil size={14} />
              </button>
              <button className="icon-btn" title="Forget this test suite" aria-label={`Forget ${p.name}`} onClick={() => setForget(p.name)}>
                <Trash2 size={14} />
              </button>
            </>
          )}
        </div>
      ))}
    </div>
  );
}

/** The page shown while no test suite is open: add the first one, or open
 * a saved one. */
export function Welcome() {
  const profiles = useStore((s) => s.profiles);
  const opening = useStore((s) => s.opening);
  const list = profiles?.list ?? [];
  const [mode, setMode] = useState<"list" | "new" | ProfileView>("list");
  // Bumped to start the form afresh.
  const [form, setForm] = useState(0);
  const editing = typeof mode === "object" ? mode : null;
  // Without saved suites there is nothing to list: the form shows.
  const showList = mode === "list" && list.length > 0;
  const done = () => {
    setForm((n) => n + 1);
    setMode("list");
  };
  return (
    <div className="welcome">
      <div className="welcome-card">
        <header>
          <div className="brand-mark" style={{ width: 40, height: 40, borderRadius: 10 }}>
            <Logo scale={2} />
          </div>
          <div>
            <h1>
              {list.length === 0 ? "Welcome to RobotRun" : "Open a test suite"}
              <BuildBadge />
            </h1>
            <p>
              {list.length === 0
                ? "Add a test suite to start: a folder of Robot Framework tests and the Python environment that runs them. You can add as many as you like and switch between them from the title bar."
                : "Pick one of your test suites, or add another."}
            </p>
          </div>
          <button className="icon-btn" title="Settings" aria-label="Settings" onClick={() => setView({ settings: true })}>
            <Settings size={16} />
          </button>
        </header>
        {opening ? (
          <div className="welcome-opening">
            <Loader2 size={16} className="spin" /> Opening {opening}… discovering its tests.
          </div>
        ) : showList ? (
          <>
            <SuiteList onEdit={(p) => setMode(p)} />
            <div className="suite-form-actions">
              <button className="btn primary" onClick={() => setMode("new")}>
                <Plus size={14} /> Add a test suite
              </button>
            </div>
          </>
        ) : (
          <>
            <h2>{editing ? `Edit ${editing.name}` : list.length === 0 ? "Your first test suite" : "New test suite"}</h2>
            <SuiteForm
              key={`${editing?.name ?? "new"}-${form}`}
              editing={editing}
              autoFocus
              cancelLabel={list.length === 0 ? "Clear" : "Back"}
              onDone={done}
              onOpened={done}
            />
          </>
        )}
      </div>
    </div>
  );
}
