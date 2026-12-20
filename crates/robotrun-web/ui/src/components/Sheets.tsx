import { useEffect, useState, type ReactNode } from "react";
import { CircleCheck, FolderOpen, Package, Pencil, Plus, RefreshCw, Trash2, TriangleAlert } from "lucide-react";
import type { ProfileView } from "../protocol";
import { command, plural, send, setView, timestamp, useStore } from "../store";

function Sheet(props: { children: ReactNode; width?: number; onClose: () => void }) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") props.onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [props]);
  return (
    <div className="scrim" onMouseDown={(event) => event.target === event.currentTarget && props.onClose()}>
      <div className="sheet" role="dialog" aria-modal style={props.width ? { width: `min(${props.width}px, calc(100vw - 40px))` } : undefined}>
        {props.children}
      </div>
    </div>
  );
}

export function Sheets() {
  const s = useStore((s) => s.s)!;
  const envPicker = useStore((s) => s.envPicker);
  const suites = useStore((s) => s.suitesSheet);
  // The session's prompts come first: they block the session.
  if (s.dialogs.cancelPrompt) return <CancelSheet />;
  if (s.dialogs.pendingDelete) return <DeleteSheet ids={s.dialogs.pendingDelete} />;
  if (s.dialogs.review) return <ReviewSheet />;
  if (envPicker) return <EnvironmentSheet />;
  if (suites) return <SuitesSheet />;
  return null;
}

function ReviewSheet() {
  const s = useStore((s) => s.s)!;
  const review = s.dialogs.review!;
  const close = () => command({ kind: "closeReview" });
  const merge = review.ok && review.kind === "merge";
  const title = merge
    ? `Merge ${review.sources.length} runs`
    : review.target
      ? `Run ${review.target}`
      : "Run selection";
  const env = s.environments.current;
  return (
    <Sheet onClose={close}>
      <header>
        <h3>{title}</h3>
        {!review.ok && <p>This run cannot start yet.</p>}
      </header>
      <div className="body">
        {review.ok ? (
          <>
            <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
              {merge ? (
                <>
                  <span className="chip">{plural(review.sources.length, "run")}, oldest first</span>
                  <span className="chip">rebot --merge: later results replace earlier ones</span>
                </>
              ) : (
                <>
                  <span className="chip" style={{ color: "var(--text)", fontWeight: 600 }}>
                    {plural(review.tests, "test")}
                  </span>
                  {!review.target && <span className="chip">Scope: {review.scopeLabel}</span>}
                  {review.filterExpression && <span className="chip">Tags: {review.filterExpression}</span>}
                </>
              )}
              <span className="chip">
                <Package size={11} />
                {env.kind === "environment" ? env.name ?? env.interpreter : env.kind === "command" ? env.program : "resolving"}
              </span>
            </div>
            {merge && (
              <ol style={{ margin: 0, paddingLeft: 20, color: "var(--muted)" }}>
                {review.sources.map((id) => {
                  const entry = s.history.entries.find((e) => e.id === id);
                  return (
                    <li key={id}>
                      {timestamp(entry?.startedMs)} · {entry?.scope ?? id}
                    </li>
                  );
                })}
              </ol>
            )}
            <div className="section-label">COMMAND</div>
            <div className="cmd">{review.command}</div>
            <div style={{ fontSize: "var(--text-xs)", color: "var(--muted)" }}>
              Output: <span className="mono">{review.outputDir}</span>
            </div>
          </>
        ) : (
          <div className="failure">
            <div className="label">BLOCKED</div>
            <pre>{review.error}</pre>
          </div>
        )}
      </div>
      <footer>
        <button className="btn" onClick={close}>
          Close
        </button>
        <button className="btn primary" disabled={!review.ok} autoFocus onClick={() => command({ kind: "confirmRun" })}>
          {merge ? "Merge" : "Run"} <span className="kbd" style={{ color: "inherit", borderColor: "currentColor" }}>⌘↩</span>
        </button>
      </footer>
    </Sheet>
  );
}

function CancelSheet() {
  const dismiss = () => command({ kind: "dismissCancel" });
  return (
    <Sheet width={460} onClose={dismiss}>
      <header>
        <h3>Stop the active run?</h3>
        <p>Robot Framework is stopped and its results are read.</p>
      </header>
      <footer>
        <button className="btn" onClick={dismiss}>
          Keep running
        </button>
        <button className="btn danger" autoFocus onClick={() => command({ kind: "confirmCancel" })}>
          Stop run
        </button>
      </footer>
    </Sheet>
  );
}

function DeleteSheet({ ids }: { ids: string[] }) {
  const entries = useStore((s) => s.s!.history.entries);
  const dismiss = () => command({ kind: "dismissDelete" });
  const losing = entries.filter((e) => !ids.includes(e.id) && e.mergedFrom.some((source) => ids.includes(source))).length;
  return (
    <Sheet width={500} onClose={dismiss}>
      <header>
        <h3>Delete {plural(ids.length, "run")}?</h3>
        <p>Their directories, with output.xml, log and report, are removed from disk.</p>
      </header>
      <div className="body">
        <ul style={{ margin: 0, paddingLeft: 20, color: "var(--muted)" }}>
          {ids.slice(0, 8).map((id) => {
            const entry = entries.find((e) => e.id === id);
            return (
              <li key={id}>
                {timestamp(entry?.startedMs)} · {entry?.scope ?? id}
              </li>
            );
          })}
          {ids.length > 8 && <li>and {ids.length - 8} more</li>}
        </ul>
        {losing > 0 && (
          <span className="chip warn">
            <TriangleAlert size={12} /> {plural(losing, "merged run")} {losing === 1 ? "loses" : "lose"} a source
          </span>
        )}
      </div>
      <footer>
        <button className="btn" autoFocus onClick={dismiss}>
          Keep
        </button>
        <button className="btn danger" onClick={() => command({ kind: "confirmDelete" })}>
          Delete
        </button>
      </footer>
    </Sheet>
  );
}

function EnvironmentSheet() {
  const env = useStore((s) => s.s!.environments);
  const active = useStore((s) => s.s!.run.active);
  const close = () => setView({ envPicker: false });
  return (
    <Sheet width={640} onClose={close}>
      <header>
        <h3>Python environment</h3>
        <p>Runs use this environment's Robot Framework (python -m robot).</p>
      </header>
      <div className="body">
        {env.warning && env.current.kind === "command" && (
          <div className="failure">
            <div className="label">ROBOT ON PATH</div>
            <pre>{env.warning}</pre>
          </div>
        )}
        {env.list.length === 0 && (
          <div style={{ color: "var(--muted)" }}>{env.scanning ? "Looking for environments…" : "No environments found."}</div>
        )}
        {env.list.map((e) => (
          <button
            key={e.interpreter}
            className={`option ${e.active ? "on" : ""}`}
            disabled={active}
            onClick={() => {
              command({ kind: "selectEnvironment", interpreter: e.interpreter });
              close();
            }}
          >
            <Package size={16} color="var(--subtle)" />
            <div className="main">
              <div style={{ fontWeight: 500 }}>
                {e.name} <span style={{ color: "var(--subtle)", fontWeight: 400 }}>· {e.source}</span>
              </div>
              <div className="sub mono">{e.interpreter}</div>
            </div>
            {e.probe === "pending" && <span className="chip">probing…</span>}
            {e.probe === "failed" && (
              <span className="chip error" title={e.error ?? ""}>
                unusable
              </span>
            )}
            {e.probe === "ready" && (
              <span className={`chip ${e.robot ? "" : "warn"}`}>
                Python {e.python} · {e.robot ? `Robot ${e.robot}` : "no Robot"}
              </span>
            )}
            {e.active && <CircleCheck size={16} color="var(--accent)" />}
          </button>
        ))}
        <button
          className={`option ${env.current.kind === "command" ? "on" : ""}`}
          disabled={active}
          onClick={() => {
            command({ kind: "selectRobotCommand" });
            close();
          }}
        >
          <Package size={16} color="var(--subtle)" />
          <div className="main">
            <div style={{ fontWeight: 500 }}>robot on PATH</div>
            <div className="sub">The configured robot.command</div>
          </div>
          {env.current.kind === "command" && <CircleCheck size={16} color="var(--accent)" />}
        </button>
      </div>
      <footer>
        <button className="btn ghost left" disabled={env.scanning} onClick={() => command({ kind: "refreshEnvironments" })}>
          <RefreshCw size={13} className={env.scanning ? "spin" : ""} /> Look again
        </button>
        <button className="btn" onClick={close}>
          Close
        </button>
      </footer>
    </Sheet>
  );
}

function SuitesSheet() {
  const profiles = useStore((s) => s.profiles);
  const error = useStore((s) => s.profilesError);
  const project = useStore((s) => s.project)!;
  const active = useStore((s) => s.s!.run.active);
  const [editing, setEditing] = useState<ProfileView | "new" | null>(null);
  const [path, setPath] = useState("");
  const close = () => setView({ suitesSheet: false });
  if (editing) return <ProfileEditor editing={editing} onDone={() => setEditing(null)} />;
  const list = profiles?.list ?? [];
  const saved = list.some((p) => p.open);
  return (
    <Sheet width={680} onClose={close}>
      <header>
        <h3>Test suites</h3>
        <p>Saved suite folders and the Python that runs each. Shared with the desktop app.</p>
      </header>
      <div className="body">
        {error && <span className="chip error">{error}</span>}
        {list.length === 0 && <div style={{ color: "var(--muted)" }}>No saved test suites yet.</div>}
        {list.map((p) => (
          <div key={p.name} className={`option ${p.open ? "on" : ""}`} style={{ cursor: "default" }}>
            <span className={`dot ${p.problem ? "role-fail" : p.open ? "role-running" : "role-idle"} role-dot`} />
            <div className="main">
              <div style={{ fontWeight: 600, display: "flex", gap: 8, alignItems: "center" }}>
                {p.name} {p.open && <span className="badge role-running" style={{ minWidth: 0 }}>OPEN</span>}
              </div>
              <div className="sub mono">{p.root}</div>
              <div className="sub">Python: {p.pythonLabel ?? "Auto-detect ([environments])"}</div>
              {p.problem && <div className="sub" style={{ color: "var(--fail)" }}>{p.problem}</div>}
            </div>
            <button
              className="btn sm"
              disabled={!!p.problem || active}
              onClick={() => {
                send({ type: "openProject", path: p.root, python: p.python });
                close();
              }}
            >
              {p.open ? "Reopen" : "Open"}
            </button>
            <button className="icon-btn" title="Edit" onClick={() => setEditing(p)}>
              <Pencil size={14} />
            </button>
            <button className="icon-btn" title="Forget this test suite" onClick={() => send({ type: "removeProfile", name: p.name })}>
              <Trash2 size={14} />
            </button>
          </div>
        ))}
        <div className="form-row" style={{ marginTop: 6 }}>
          <label>Open a folder</label>
          <div style={{ display: "flex", gap: 6 }}>
            <div className="field" style={{ flex: 1 }}>
              <FolderOpen size={14} />
              <input
                placeholder="/path/to/robot/tests or ~/project/tests"
                value={path}
                onChange={(event) => setPath(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && path.trim()) {
                    send({ type: "openProject", path: path.trim() });
                    close();
                  }
                }}
              />
            </div>
            <button
              className="btn"
              disabled={!path.trim() || active}
              onClick={() => {
                send({ type: "openProject", path: path.trim() });
                close();
              }}
            >
              Open
            </button>
          </div>
        </div>
      </div>
      <footer>
        {!saved && (
          <button
            className="btn ghost left"
            onClick={() =>
              setEditing({ name: project.name, root: project.root, python: null, pythonLabel: null, problem: null, open: true })
            }
          >
            Save the open project
          </button>
        )}
        <button className="btn" onClick={close}>
          Close
        </button>
        <button className="btn primary" onClick={() => setEditing("new")}>
          <Plus size={14} /> New test suite
        </button>
      </footer>
    </Sheet>
  );
}

function ProfileEditor({ editing, onDone }: { editing: ProfileView | "new"; onDone: () => void }) {
  const existing = editing === "new" ? null : editing;
  const isSaved = useStore((s) => s.profiles?.list.some((p) => p.name === existing?.name) ?? false);
  const [name, setName] = useState(existing?.name ?? "");
  const [root, setRoot] = useState(existing?.root ?? "");
  const [python, setPython] = useState<string>(existing?.python ?? "");
  const found = useStore((s) => s.suiteEnvironments);
  useEffect(() => {
    if (!root.trim()) return;
    const id = setTimeout(() => send({ type: "discoverEnvironments", path: root.trim() }), 300);
    return () => clearTimeout(id);
  }, [root]);
  const save = (open: boolean) => {
    send({
      type: "saveProfile",
      editing: isSaved ? existing!.name : null,
      profile: { name: name.trim(), root: root.trim(), ...(python ? { python } : {}) },
    });
    if (open) {
      send({ type: "openProject", path: root.trim(), python: python || null });
      setView({ suitesSheet: false });
    } else {
      send({ type: "profiles" });
      onDone();
    }
  };
  const envs = found && found.path === root.trim() ? found.list : [];
  return (
    <Sheet width={640} onClose={onDone}>
      <header>
        <h3>{isSaved ? `Edit ${existing!.name}` : "New test suite"}</h3>
      </header>
      <div className="body">
        <div className="form-row">
          <label>Name</label>
          <div className="field">
            <input value={name} autoFocus placeholder="e.g. API tests" onChange={(e) => setName(e.target.value)} />
          </div>
        </div>
        <div className="form-row">
          <label>Suite folder</label>
          <div className="field">
            <FolderOpen size={14} />
            <input value={root} placeholder="/path/to/tests" onChange={(e) => setRoot(e.target.value)} />
          </div>
        </div>
        <div className="form-row">
          <label>Python environment</label>
          <button className={`option ${python === "" ? "on" : ""}`} onClick={() => setPython("")}>
            <div className="main">
              <div>Auto-detect</div>
              <div className="sub">The [environments] discovery picks one</div>
            </div>
          </button>
          {envs.map((env) => (
            <button
              key={env.interpreter}
              className={`option ${python === env.interpreter ? "on" : ""}`}
              onClick={() => setPython(env.interpreter)}
            >
              <div className="main">
                <div>
                  {env.name} <span style={{ color: "var(--subtle)" }}>· {env.source}</span>
                </div>
                <div className="sub mono">{env.interpreter}</div>
              </div>
            </button>
          ))}
          <div className="field">
            <Package size={14} />
            <input
              placeholder="Other venv folder or Python interpreter path"
              value={envs.some((e) => e.interpreter === python) ? "" : python}
              onChange={(e) => setPython(e.target.value)}
            />
          </div>
        </div>
      </div>
      <footer>
        <button className="btn left" onClick={onDone}>
          Back
        </button>
        <button className="btn" disabled={!name.trim() || !root.trim()} onClick={() => save(false)}>
          Save
        </button>
        <button className="btn primary" disabled={!name.trim() || !root.trim()} onClick={() => save(true)}>
          Save and open
        </button>
      </footer>
    </Sheet>
  );
}
