import { useMemo } from "react";
import { CircleCheck, CircleX, RotateCcw } from "lucide-react";
import { failures } from "../derive";
import { revealTest, reviewRun, useStore } from "../store";
import { PaneGrip } from "./Workspace";

export function Failures() {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const list = useMemo(() => failures(project, s), [project, s]);
  const ran = s.run.verdict !== "idle" || s.run.active;
  return (
    <div className="panel">
      <div className="panel-header">
        <CircleX size={16} />
        <span className="title">Failures</span>
        <span className={`count ${list.length ? "role-fail" : ""}`}>{list.length}</span>
        <div className="spacer" />
        <button
          className="icon-btn"
          title="Rerun the failed tests"
          disabled={list.length === 0 || s.run.active}
          onClick={() => reviewRun({ kind: "reviewFailed" })}
        >
          <RotateCcw size={15} />
        </button>
        <PaneGrip />
      </div>
      {list.length === 0 ? (
        <div className="empty">
          {ran ? <CircleCheck size={26} color="var(--pass)" /> : <CircleX size={26} />}
          <strong style={ran ? { color: "var(--pass)" } : undefined}>{ran ? "No failures" : "Failures land here"}</strong>
          <span>
            {!ran
              ? "Failed tests and their messages show up as soon as Robot reports them."
              : s.run.active
                ? "So far, so good."
                : "Every finished test passed or was skipped."}
          </span>
        </div>
      ) : (
        <div className="feed">
          {list.map(({ test, message }) => {
            const t = project.tests[test];
            return (
              <button key={test} className="fcard" onClick={() => revealTest(test)}>
                <div className="name">{t.name}</div>
                <div className="suite">{t.suite}</div>
                {message && <pre>{message}</pre>}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}
