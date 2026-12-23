import { useMemo, useRef } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { CircleCheck, CircleX, RotateCcw, TriangleAlert } from "lucide-react";
import type { Sections } from "../protocol";
import { type Failure, failures } from "../derive";
import { revealTest, reviewRun, useStore } from "../store";
import { PaneGrip } from "./Workspace";

/** What the empty pane says. Only a run that passed gets the green tick: a
 * run that broke or was stopped proves nothing about the tests it never ran. */
function noFailures(run: Sections["run"]): { tone: "pass" | "warn" | "idle"; title: string; text: string } {
  if (run.active) return { tone: "pass", title: "No failures", text: "So far, so good." };
  switch (run.verdict) {
    case "passed":
      return { tone: "pass", title: "No failures", text: "Every finished test passed or was skipped." };
    case "cancelled":
      return { tone: "warn", title: "No failures reported", text: "The run was stopped before it finished." };
    case "error":
      return {
        tone: "warn",
        title: "No failures reported",
        text: "The run ended with an error, so its tests may not have run. The Console tab shows what happened.",
      };
    case "failed":
      return { tone: "warn", title: "Failures not shown", text: "The failed tests are no longer in this test suite." };
    default:
      return {
        tone: "idle",
        title: "Failures land here",
        text: "Failed tests and their messages show up as soon as Robot reports them.",
      };
  }
}

export function Failures() {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const list = useMemo(() => failures(project, s), [project, s]);
  const empty = noFailures(s.run);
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
          {empty.tone === "pass" && <CircleCheck size={26} color="var(--pass)" />}
          {empty.tone === "warn" && <TriangleAlert size={26} color="var(--skip)" />}
          {empty.tone === "idle" && <CircleX size={26} />}
          <strong style={empty.tone === "pass" ? { color: "var(--pass)" } : undefined}>{empty.title}</strong>
          <span>{empty.text}</span>
        </div>
      ) : (
        <Feed list={list} />
      )}
    </div>
  );
}

/** Only the cards on screen are mounted: when a whole environment is down
 * every test fails, and this pane updates with each of them. */
function Feed({ list }: { list: Failure[] }) {
  const project = useStore((s) => s.project)!;
  const scroller = useRef<HTMLDivElement>(null);
  const virtual = useVirtualizer({
    count: list.length,
    getScrollElement: () => scroller.current,
    // Names and messages wrap: cards are measured, by test.
    estimateSize: () => 120,
    getItemKey: (index) => list[index].test,
    gap: 8,
    paddingStart: 10,
    paddingEnd: 10,
    overscan: 4,
  });
  return (
    <div className="feed" ref={scroller}>
      <div style={{ height: virtual.getTotalSize(), position: "relative" }}>
        {virtual.getVirtualItems().map((item) => {
          const { test, message } = list[item.index];
          const t = project.tests[test];
          return (
            <button
              key={item.key}
              data-index={item.index}
              ref={virtual.measureElement}
              className="fcard"
              style={{ transform: `translateY(${item.start}px)` }}
              onClick={() => revealTest(test)}
            >
              <div className="name">{t.name}</div>
              <div className="suite">{t.suite}</div>
              {message && <pre>{message}</pre>}
            </button>
          );
        })}
      </div>
    </div>
  );
}
