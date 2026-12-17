import { useMemo } from "react";
import {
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
import { artifactUrl, countRoles, elapsedMs, phase, shortSuite, tiles, useNow, viewingOlder } from "../derive";
import { ago, command, duration, persist, plural, revealTest, setView, testRole, timestamp, useStore } from "../store";

export function Dashboard() {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const run = s.run;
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
        return { Icon: CircleX, title: `${plural(run.failed, "test")} failed` };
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
      return (
        <>
          Now running <b>{test.name}</b> · {test.suite}
        </>
      );
    }
    if (run.active) return "Waiting for the first test…";
    if (run.verdict === "idle") return "Select tests in the explorer, then press Run selected.";
    return `Finished in ${duration(elapsed)}${run.exitCode !== null ? ` · exit ${run.exitCode}` : ""}`;
  })();

  const rate = done > 0 ? Math.round((run.passed / done) * 100) : null;
  const eta = run.active && done > 0 && remaining > 0 ? (elapsed / done) * remaining : null;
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
                const latest = s.history.entries.find((e) => !e.broken);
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
          <div style={{ flex: 1, minWidth: 0 }}>
            <h1>{hero.title}</h1>
            <p>{subtitle}</p>
          </div>
          {artifacts && (
            <div style={{ display: "flex", gap: 6 }}>
              {artifacts.log && (
                <button className="btn primary" onClick={() => setView({ tab: "log" })}>
                  <Eye size={14} /> View log
                </button>
              )}
              {artifacts.report && (
                <a className="btn" href={artifactUrl(artifacts.id, "report.html")} target="_blank" rel="noreferrer">
                  Report <ExternalLink size={12} />
                </a>
              )}
            </div>
          )}
        </div>
        <div className="kpis">
          <Kpi role="pass" label="Passed" value={run.passed} caption={rate === null ? "—" : `${rate}% pass rate`} />
          <Kpi
            role="fail"
            label="Failed"
            value={run.failed}
            caption={run.failed === 0 ? "none so far" : "see Failures →"}
          />
          <Kpi role="skip" label="Skipped" value={run.skipped} caption="" />
          <Kpi role="idle" label="Remaining" value={remaining} caption={`of ${total} planned`} />
          <Kpi
            role="running"
            label="Duration"
            value={duration(elapsed)}
            caption={run.active ? (eta === null ? "estimating…" : `≈ ${duration(Math.round(eta))} left`) : "last run"}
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
        <TestMap />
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

const MAX_TILES = 1500;

function TestMap() {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const mapView = useStore((s) => s.mapView);
  const focused = useStore((s) => s.focused);
  const shown = useMemo(() => tiles(project, s), [project, s]);
  const size = shown.length <= 60 ? 22 : shown.length <= 300 ? 16 : 12;
  const gap = shown.length <= 60 ? 5 : shown.length <= 300 ? 4 : 3;
  const focusedTest = useMemo(() => {
    const node = project.nodes.find((n) => n.key === focused);
    return node?.kind === "test" ? node.tests[0] : null;
  }, [focused, project.nodes]);
  const rootName = project.suites[0]?.longName.split(".")[0] ?? "";

  const families = useMemo(() => {
    const bySuite = new Map<string, number[]>();
    for (const test of shown.slice(0, MAX_TILES)) {
      const suite = project.tests[test].suite;
      const list = bySuite.get(suite) ?? [];
      list.push(test);
      bySuite.set(suite, list);
    }
    return [...bySuite.entries()];
  }, [shown, project.tests]);

  const tile = (test: number) => {
    const role = testRole(s, test);
    const t = project.tests[test];
    return (
      <button
        key={test}
        className={`tile role-${role} ${role === "running" ? "pulse" : ""} ${focusedTest === test ? "focused" : ""}`}
        style={{ width: size, height: size, borderRadius: size / 4 }}
        title={`${t.suite} · ${t.name}`}
        onClick={() => revealTest(test)}
      />
    );
  };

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
              onClick={() => {
                persist("mapView", value);
                setView({ mapView: value });
              }}
            >
              {label}
            </button>
          ))}
        </div>
        <div className="spacer" />
        <div className="legend">
          <span>
            <i className="role-pass role-dot" /> passed
          </span>
          <span>
            <i className="role-fail role-dot" /> failed
          </span>
          <span>
            <i className="role-skip role-dot" /> skipped
          </span>
          <span>
            <i className="role-running role-dot" /> running
          </span>
          <span>
            <i style={{ background: "var(--idle-soft)" }} /> pending
          </span>
        </div>
      </div>
      {shown.length === 0 ? (
        <div style={{ color: "var(--muted)", padding: "8px 0" }}>
          {mapView === "family"
            ? "Run tests to see each suite file's results here."
            : "Run tests to see every result in execution order."}
        </div>
      ) : mapView === "whole" ? (
        <div className="tiles" style={{ gap }}>
          {shown.slice(0, MAX_TILES).map(tile)}
        </div>
      ) : (
        families.map(([suite, tests]) => {
          const c = countRoles(s, tests);
          const finished = c.pass + c.fail + c.skip;
          const familyRole = c.running ? "running" : c.fail ? "fail" : c.idle ? "idle" : c.pass ? "pass" : "skip";
          const path = project.suites.find((x) => x.longName === suite)?.path;
          return (
            <div className="family" key={suite}>
              <div className="family-info" title={path}>
                <div className="family-name">
                  <span className={`dot sm role-${familyRole} role-dot`} />
                  <span>{shortSuite(suite, rootName)}</span>
                </div>
                <div className="family-meta" style={c.fail ? { color: "var(--fail)" } : undefined}>
                  {finished}/{tests.length} · {c.fail} failed · {c.skip} skipped
                </div>
                <div className="minibar">
                  <div className="role-pass role-dot" style={{ width: `${(c.pass / tests.length) * 100}%` }} />
                  <div className="role-fail role-dot" style={{ width: `${(c.fail / tests.length) * 100}%` }} />
                  <div className="role-skip role-dot" style={{ width: `${(c.skip / tests.length) * 100}%` }} />
                </div>
              </div>
              <div className="tiles" style={{ gap, alignContent: "flex-start", flex: 1 }}>
                {tests.map(tile)}
              </div>
            </div>
          );
        })
      )}
      {shown.length > MAX_TILES && (
        <div style={{ color: "var(--muted)", marginTop: 8 }}>+{shown.length - MAX_TILES} more</div>
      )}
    </div>
  );
}
