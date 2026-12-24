import { useEffect, useState, type ReactNode } from "react";
import { CircleCheck, FolderOpen, Package, Plus, RefreshCw, RotateCcw, TriangleAlert } from "lucide-react";
import { attemptsLabel } from "./Toolbar";
import type { ProfileView } from "../protocol";
import { SuiteForm, SuiteList } from "./Suites";
import { command, frontDialog, plural, send, setView, timestamp, useStore } from "../store";
import { keyLabel } from "../keys";

function Sheet(props: {
  children: ReactNode;
  width?: number;
  onClose: () => void;
  /** It holds typed text: a click beside it does not throw that away. */
  keep?: boolean;
}) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // The settings pane, when open, is above the sheet and closes first.
      if (event.key === "Escape" && !event.defaultPrevented && !useStore.getState().settings) props.onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [props]);
  return (
    <div className="scrim" onMouseDown={(event) => event.target === event.currentTarget && !props.keep && props.onClose()}>
      <div className="sheet" role="dialog" aria-modal style={props.width ? { width: `min(${props.width}px, calc(100vw - 40px))` } : undefined}>
        {props.children}
      </div>
    </div>
  );
}

export function Sheets() {
  const pendingDelete = useStore((s) => s.s!.dialogs.pendingDelete);
  switch (useStore(frontDialog)) {
    case "cancel":
      return <CancelSheet />;
    case "delete":
      return <DeleteSheet ids={pendingDelete!} />;
    case "review":
      return <ReviewSheet />;
    case "environment":
      return <EnvironmentSheet />;
    case "suites":
      return <SuitesSheet />;
    default:
      return null;
  }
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
                  <label className="chip rerun-chip" title="Rerun the failed tests automatically when the run ends">
                    <RotateCcw size={11} />
                    Rerun failures
                    <select
                      value={s.run.rerunFailed}
                      onChange={(event) => command({ kind: "setRerunFailed", attempts: Number(event.target.value) })}
                    >
                      {[0, 1, 2, 3].map((n) => (
                        <option key={n} value={n}>
                          {attemptsLabel(n).toLowerCase()}
                        </option>
                      ))}
                    </select>
                  </label>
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
            {review.env.length > 0 && (
              <>
                <div className="section-label">ENVIRONMENT OVERRIDES</div>
                <div className="cmd">
                  {review.env.map(({ name, value }) => (
                    <div key={name}>{value === null ? `unset ${name}` : `${name}=${value}`}</div>
                  ))}
                </div>
              </>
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
          {merge ? "Merge" : "Run"} <span className="kbd" style={{ color: "inherit", borderColor: "currentColor" }}>{keyLabel("mod+enter")}</span>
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
  // `--python` is a command too, but not the one on PATH.
  const onPath = env.current.kind === "command" && !env.current.python;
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
          className={`option ${onPath ? "on" : ""}`}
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
          {onPath && <CircleCheck size={16} color="var(--accent)" />}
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
  const project = useStore((s) => s.project)!;
  const configured = useStore((s) => s.configured);
  const profiles = useStore((s) => s.profiles);
  const initial = useStore((s) => s.suitesSheetNew);
  const [editing, setEditing] = useState<ProfileView | "new" | null>(initial ? "new" : null);
  const [path, setPath] = useState("");
  const active = useStore((s) => s.s!.run.active);
  const close = () => setView({ suitesSheet: false, suitesSheetNew: false });
  const list = profiles?.list ?? [];
  const saved = list.some((p) => p.open);
  if (editing) {
    const existing = editing === "new" ? null : editing;
    return (
      <Sheet width={680} onClose={close} keep>
        <header>
          <h3>{existing ? `Edit ${existing.name}` : "New test suite"}</h3>
          <p>A suite folder and the Python environment that runs it.</p>
        </header>
        <div className="body">
          <SuiteForm
            editing={existing}
            initial={editing === "new" && !saved && configured && !initial ? { name: project.name, root: project.root } : undefined}
            autoFocus
            onDone={() => (initial ? close() : setEditing(null))}
            onOpened={close}
          />
        </div>
      </Sheet>
    );
  }
  return (
    <Sheet width={720} onClose={close}>
      <header>
        <h3>Test suites</h3>
        <p>Your suite folders and the Python environment that runs each.</p>
      </header>
      <div className="body">
        {list.length === 0 && <div style={{ color: "var(--muted)" }}>No saved test suites yet.</div>}
        <SuiteList onEdit={setEditing} onOpen={close} />
        <div className="form-row" style={{ marginTop: 6 }}>
          <label>Open a folder without saving it</label>
          <div style={{ display: "flex", gap: 6 }}>
            <div className="field" style={{ flex: 1 }}>
              <FolderOpen size={14} />
              <input
                placeholder="/path/to/robot/tests or ~/project/tests"
                value={path}
                onChange={(event) => setPath(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && path.trim() && !active) {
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
        {!saved && configured && (
          <button className="btn ghost left" onClick={() => setEditing("new")}>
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
