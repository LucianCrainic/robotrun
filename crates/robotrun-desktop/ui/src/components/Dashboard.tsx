import { useMemo } from "react";
import {
  ArrowUpNarrowWide,
  CircleCheck,
  CircleX,
  ExternalLink,
  Eye,
  Gauge,
  Grid3x3,
  History,
  Hourglass,
  PlayCircle,
  Square,
  TriangleAlert,
} from "lucide-react";
import type { ProjectView } from "../protocol";
import { artifactUrl, countRoles, elapsedMs, estimate, familiesOf, latestEntry, phase, useNow, useTiles, viewingOlder } from "../derive";
import { ago, clock, coarse, command, duration, plural, revealTest, setView, timestamp, useStore } from "../store";
import { type MapCell, setPrefs, usePrefs } from "../prefs";
import { openArtifact } from "../desktop";
import { PaneGrip } from "./Workspace";
import { HeatMap } from "./HeatMap";
import { TestTip } from "./TestTip";

export function Dashboard() {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const run = s.run;
  const failuresHint = usePrefs((p) => {
    if (p.layout.hidden.includes("failures")) return "see the Results tab";
    const arrows = { left: "←", right: "→", top: "↑", bottom: "↓" };
    return `see Failures ${arrows[p.layout.dock.failures]}`;
  });
  const now = useNow(run.active);
  const elapsed = elapsedMs(s, now);
  const older = viewingOlder(s);
  const { role } = phase(s);
  const done = run.passed + run.failed + run.skipped;
  const total = run.planned;
  const remaining = Math.max(0, total - done);
  const runningTest = run.active ? s.statuses.running : null;

  const hero = (() => {
    if (run.phase === "launching") return { Icon: Hourglass, title: "Starting Robot Framework…" };
    if (run.active) return { Icon: PlayCircle, title: "Running" };
    switch (run.verdict) {
      case "passed":
        return { Icon: CircleCheck, title: "All tests passed" };
      case "failed":
        // No failed test means no results: they are loading, or cannot be read.
        return { Icon: CircleX, title: run.failed > 0 ? `${plural(run.failed, "test")} failed` : "Run failed" };
      case "cancelled":
        return { Icon: Square, title: "Run cancelled" };
      case "error":
        return { Icon: TriangleAlert, title: "Execution error" };
      default:
        return { Icon: Gauge, title: "Ready" };
    }
  })();

  const subtitle = (() => {
    if (runningTest !== null) {
      const test = project.tests[runningTest];
      const since = run.runningSinceMs;
      return (
        <>
          Now running <b>{test.name}</b> · {test.suite}
          {since !== null && <span className="since"> · {coarse(Math.max(0, now - since))}</span>}
        </>
      );
    }
    if (run.active && total > 0 && remaining === 0) return "Robot is writing the results…";
    if (run.active) return done > 0 ? "Waiting for the next test…" : "Waiting for the first test…";
    if (run.verdict === "idle") return "Select tests in the explorer, then press Run selected.";
    return `Finished in ${duration(elapsed)}${run.exitCode !== null ? ` · exit ${run.exitCode}` : ""}`;
  })();

  // As in Monitor: a skipped test neither passed nor failed.
  const decided = run.passed + run.failed;
  const rate = decided > 0 ? Math.round((run.passed / decided) * 100) : null;
  const eta = estimate(s, elapsed, now);
  const pct = total > 0 ? Math.round((done / total) * 100) : 0;
  const artifacts = run.artifacts;

  return (
    <div className="panel">
      <div className="dashboard">
        {older && (
          <div className="banner">
            <History size={16} />
            <span style={{ flex: 1 }}>
              {older.mergedFrom.length > 0
                ? `Viewing a merge of ${older.mergedFrom.length} runs from ${timestamp(older.startedMs)}`
                : `Viewing the run from ${timestamp(older.startedMs)} · ${ago(older.startedMs)}`}
            </span>
            <button
              className="btn sm"
              onClick={() => {
                const latest = latestEntry(s);
                if (latest) command({ kind: "viewRun", id: latest.id });
              }}
            >
              Show latest
            </button>
          </div>
        )}
        <div className="hero">
          <div className={`hero-icon role-${role} role-bg`}>
            <hero.Icon size={22} />
          </div>
          <div className="hero-text">
            <h1>{hero.title}</h1>
            <p>{subtitle}</p>
          </div>
          {artifacts && (
            <div style={{ display: "flex", gap: 6, alignSelf: "center" }}>
              {artifacts.log && (
                <button className="btn primary" onClick={() => setView({ tab: "log" })}>
                  <Eye size={14} /> View log
                </button>
              )}
              {artifacts.report && (
                <a
                  className="btn"
                  href={artifactUrl(artifacts.id, "report.html")}
                  target="_blank"
                  rel="noreferrer"
                  onClick={(event) => openArtifact(event, artifacts.id, "report.html")}
                >
                  Report <ExternalLink size={12} />
                </a>
              )}
            </div>
          )}
          <PaneGrip />
        </div>
        <div className="kpis">
          <Kpi role="pass" label="Passed" value={run.passed} caption={rate === null ? "—" : `${rate}% pass rate`} />
          <Kpi
            role="fail"
            label="Failed"
            value={run.failed}
            caption={run.failed === 0 ? "none so far" : failuresHint}
          />
          <Kpi role="skip" label="Skipped" value={run.skipped} caption="" />
          <Kpi role="idle" label="Remaining" value={remaining} caption={`of ${total} planned`} />
          <Kpi
            role="running"
            label="Duration"
            value={duration(elapsed)}
            caption={
              run.active
                ? eta === null
                  ? "estimating…"
                  : `≈ ${coarse(eta.left)} left · ends ${clock(eta.at)}`
                : "last run"
            }
          />
        </div>
        <div>
          <div className="progress">
            {total > 0 && (
              <>
                <div className="role-pass role-dot" style={{ width: `${(run.passed / total) * 100}%` }} />
                <div className="role-fail role-dot" style={{ width: `${(run.failed / total) * 100}%` }} />
                <div className="role-skip role-dot" style={{ width: `${(run.skipped / total) * 100}%` }} />
                {run.active && remaining > 0 && <div className="edge" />}
              </>
            )}
          </div>
          <div className="progress-caption">
            <span>
              {done} of {plural(total, "test")} finished
            </span>
            <span>{pct}%</span>
          </div>
        </div>
        <TestMap now={now} />
      </div>
    </div>
  );
}

function Kpi(props: { role: string; label: string; value: number | string; caption: string }) {
  const zero = props.value === 0;
  return (
    <div className="kpi">
      <div className="label">
        <span className={`dot sm role-${props.role} role-dot`} />
        {props.label}
      </div>
      <div className={`value ${zero ? "zero" : ""}`}>{props.value}</div>
      <div className="caption">{props.caption || " "}</div>
    </div>
  );
}

/** Cell sizes of the test map in px; `auto` follows the number of tests. */
const CELLS: Record<MapCell, number | undefined> = { auto: undefined, small: 9, medium: 14, large: 22 };

function TestMap({ now }: { now: number }) {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const mapView = usePrefs((p) => p.mapView);
  const focused = useStore((s) => s.focused);
  const failedFirst = usePrefs((p) => p.mapFailedFirst);
  const cell = usePrefs((p) => p.mapCell);
  const shown = useTiles(project, s);
  const codes = s.statuses.codes;
  const running = s.run.active ? s.statuses.running : null;
  const focusedTest = useMemo(() => {
    const node = project.nodes.find((n) => n.key === focused);
    return node?.kind === "test" ? node.tests[0] : null;
  }, [focused, project.nodes]);

  // Failures-first only reorders when the set of failing suites changes.
  const failingKey = failedFirst ? familiesWithFailures(project, shown, codes) : "";
  const groups = useMemo(() => {
    if (mapView === "whole") return [{ key: "all", label: "", tests: shown }];
    const families = familiesOf(project, shown);
    if (!failingKey) return families;
    const failing = new Set(failingKey.split("\n"));
    return [...families.filter((f) => failing.has(f.key)), ...families.filter((f) => !failing.has(f.key))];
  }, [mapView, project, shown, failingKey]);

  const c = useMemo(() => countRoles(s, shown), [s, shown]);
  return (
    <div className="map">
      <div className="map-head">
        <Grid3x3 size={15} />
        <span style={{ fontWeight: 600 }}>Test map</span>
        <div className="segmented" style={{ marginLeft: 8 }}>
          {(
            [
              ["family", "By family"],
              ["whole", "Whole suite"],
            ] as const
          ).map(([value, label]) => (
            <button
              key={value}
              className={mapView === value ? "on" : ""}
              onClick={() => setPrefs({ mapView: value })}
            >
              {label}
            </button>
          ))}
        </div>
        {mapView === "family" && (
          <button
            className={`chip-toggle ${failedFirst ? "on" : ""}`}
            title="Put suites with failures at the top"
            onClick={() => setPrefs({ mapFailedFirst: !failedFirst })}
          >
            <ArrowUpNarrowWide size={12} /> Failed first
          </button>
        )}
        <div className="spacer" />
        <div className="legend">
          <span>
            <i className="role-pass role-dot" /> {c.pass} passed
          </span>
          <span>
            <i className="role-fail role-dot" /> {c.fail} failed
          </span>
          <span>
            <i className="role-skip role-dot" /> {c.skip} skipped
          </span>
          {c.running > 0 && (
            <span>
              <i className="role-running role-dot" /> running
            </span>
          )}
          <span>
            <i style={{ background: "var(--idle-soft)" }} /> {c.idle} pending
          </span>
        </div>
      </div>
      {shown.length === 0 ? (
        <div className="map-empty">
          {mapView === "family"
            ? "Run tests to see each suite file's results here."
            : "Run tests to see every result in execution order."}
        </div>
      ) : (
        <HeatMap
          groups={groups}
          layout={mapView === "whole" ? "grid" : "rows"}
          maxCell={CELLS[cell]}
          codes={codes}
          running={running}
          focused={focusedTest}
          onPick={revealTest}
          describe={(test) => <TestTip project={project} s={s} test={test} now={now} />}
        />
      )}
    </div>
  );
}

/** The suites (newline-joined) with a failed test among `tests`. */
function familiesWithFailures(project: ProjectView, tests: number[], codes: string) {
  const failing = new Set<string>();
  for (const test of tests) if (codes[test] === "F") failing.add(project.tests[test].suite);
  return [...failing].join("\n");
}
