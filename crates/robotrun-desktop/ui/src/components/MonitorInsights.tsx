// The monitor's insight strip, under the heat map: statistics of the run with
// a duration histogram, its slowest tests, progress per suite file, and the
// trend of recent runs. Everything is derived from the sections the server
// already sends (results, statuses, history): no extra protocol.
import { useMemo } from "react";
import type { HistoryEntry, ProjectView, Sections } from "../protocol";
import { familiesOf } from "../derive";
import { clock, coarse, plural } from "../store";

type Code = "P" | "F" | "S";
const ROLE: Record<Code, string> = { P: "pass", F: "fail", S: "skip" };

/** Durations of the shown run's finished tests, in ms, with their codes. */
function durations(s: Sections, shown: number[]) {
  const out: { test: number; ms: number; code: Code }[] = [];
  for (const test of shown) {
    const result = s.results[test];
    if (!result || result.elapsedMs === null) continue;
    const code: Code = result.status === "pass" ? "P" : result.status === "fail" ? "F" : "S";
    out.push({ test, ms: result.elapsedMs, code });
  }
  return out;
}

function quantile(sorted: number[], q: number) {
  if (sorted.length === 0) return 0;
  const at = (sorted.length - 1) * q;
  const low = Math.floor(at);
  const high = Math.ceil(at);
  return sorted[low] + (sorted[high] - sorted[low]) * (at - low);
}

/** Tests per minute, short: 0.8/min, 42/min, 6.3k/min. */
export function perMinuteLabel(perMinute: number) {
  if (perMinute >= 1000) return `${(perMinute / 1000).toFixed(1)}k/min`;
  return `${perMinute.toFixed(perMinute < 10 ? 1 : 0)}/min`;
}

/** A duration short enough for a stat tile: 840 ms, 4.2 s, 3m 10s. */
export function short(ms: number) {
  if (ms < 1000) return `${Math.round(ms)} ms`;
  if (ms < 10_000) return `${(ms / 1000).toFixed(1)} s`;
  return coarse(ms);
}

const BUCKETS: [number, string][] = [
  [1000, "<1s"],
  [5000, "1–5s"],
  [30_000, "5–30s"],
  [120_000, "30s–2m"],
  [600_000, "2–10m"],
  [Infinity, ">10m"],
];

export function Stats({ s, shown, elapsed }: { s: Sections; shown: number[]; elapsed: number }) {
  const data = useMemo(() => {
    const list = durations(s, shown);
    const sorted = list.map((d) => d.ms).sort((a, b) => a - b);
    const total = sorted.reduce((sum, ms) => sum + ms, 0);
    const buckets = BUCKETS.map(() => ({ P: 0, F: 0, S: 0 }));
    for (const d of list) buckets[BUCKETS.findIndex(([limit]) => d.ms < limit)][d.code]++;
    // Trim empty buckets at both ends, keep the gaps between.
    const used = buckets.map((b) => b.P + b.F + b.S);
    const first = used.findIndex((n) => n > 0);
    const last = used.length - 1 - [...used].reverse().findIndex((n) => n > 0);
    return {
      count: sorted.length,
      total,
      median: quantile(sorted, 0.5),
      p90: quantile(sorted, 0.9),
      max: sorted[sorted.length - 1] ?? 0,
      buckets: first < 0 ? [] : buckets.slice(first, last + 1).map((b, i) => ({ ...b, label: BUCKETS[first + i][1] })),
    };
  }, [s.results, shown]); // eslint-disable-line react-hooks/exhaustive-deps
  const run = s.run;
  const finished = run.passed + run.failed + run.skipped;
  const decided = run.passed + run.failed;
  const passRate = decided > 0 ? Math.round((run.passed / decided) * 100) : null;
  const perMinute = elapsed > 0 && finished > 0 ? (finished / elapsed) * 60_000 : null;
  const tallest = Math.max(1, ...data.buckets.map((b) => b.P + b.F + b.S));
  // Test time is wall time minus Robot's own overhead (imports, setups,
  // keywords outside tests): how much of the run tests took.
  const busy = elapsed > 0 && data.total > 0 ? Math.min(100, Math.round((data.total / elapsed) * 100)) : null;
  return (
    <div className="mon-card ins">
      <div className="mon-label">Statistics</div>
      <div className="mon-stats">
        <Stat label="Pass rate" value={passRate === null ? "—" : `${passRate}%`} role={passRate === null ? "" : passRate === 100 ? "pass" : "fail"} />
        <Stat label="Throughput" value={perMinute === null ? "—" : perMinuteLabel(perMinute)} />
        <Stat label="Median test" value={data.count ? short(data.median) : "—"} />
        <Stat label="90th percentile" value={data.count ? short(data.p90) : "—"} />
        <Stat label="Longest test" value={data.count ? short(data.max) : "—"} />
        <Stat label="In tests" value={busy === null ? "—" : `${busy}%`} hint="Share of the run's wall time spent inside tests" />
      </div>
      {data.buckets.length > 0 && (
        <div className="mon-hist" aria-label="Test durations">
          {data.buckets.map((b) => {
            const sum = b.P + b.F + b.S;
            return (
              <div key={b.label} className="mon-hist-col" title={`${b.label}: ${plural(sum, "test")}`}>
                <div className="mon-hist-n">{sum || ""}</div>
                <div className="mon-bar">
                  <div className="role-skip role-dot" style={{ height: `${(b.S / tallest) * 100}%` }} />
                  <div className="role-fail role-dot" style={{ height: `${(b.F / tallest) * 100}%` }} />
                  <div className="role-pass role-dot" style={{ height: `${(b.P / tallest) * 100}%` }} />
                </div>
                <div className="mon-hist-label">{b.label}</div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

function Stat({ label, value, role, hint }: { label: string; value: string; role?: string; hint?: string }) {
  return (
    <div className="mon-stat" title={hint}>
      <div className="mon-stat-value">
        {role ? <span className={`dot sm role-${role} role-dot`} /> : null}
        {value}
      </div>
      <div className="mon-stat-label">{label}</div>
    </div>
  );
}

export function Slowest({ project, s, shown }: { project: ProjectView; s: Sections; shown: number[] }) {
  const top = useMemo(
    () =>
      durations(s, shown)
        .sort((a, b) => b.ms - a.ms)
        .slice(0, 6),
    [s.results, shown], // eslint-disable-line react-hooks/exhaustive-deps
  );
  const max = top[0]?.ms ?? 1;
  return (
    <div className="mon-card ins">
      <div className="mon-label">Slowest tests</div>
      {top.length === 0 ? (
        <div className="mon-muted">Appears as tests finish.</div>
      ) : (
        <ul className="mon-rank">
          {top.map((d) => (
            <li key={d.test} title={`${project.tests[d.test].suite}.${project.tests[d.test].name}`}>
              <div className="mon-rank-head">
                <span className="mon-rank-name">{project.tests[d.test].name}</span>
                <span className="mon-rank-value">{short(d.ms)}</span>
              </div>
              <div className="mon-rank-track">
                <div className={`role-${ROLE[d.code]} role-dot`} style={{ width: `${Math.max(2, (d.ms / max) * 100)}%` }} />
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function Suites({ project, s, shown }: { project: ProjectView; s: Sections; shown: number[] }) {
  const rows = useMemo(() => {
    const groups = familiesOf(project, shown).map((group, order) => {
      const counts = { P: 0, F: 0, S: 0, left: 0 };
      for (const test of group.tests) {
        const code = s.statuses.codes[test];
        if (code === "P" || code === "F" || code === "S") counts[code]++;
        else counts.left++;
      }
      return { ...group, counts, order, total: group.tests.length };
    });
    // Failing suites first, then those still running, then the rest in order.
    const rank = (g: (typeof groups)[number]) => (g.counts.F > 0 ? 0 : g.counts.left > 0 && g.counts.left < g.total ? 1 : 2);
    return groups.sort((a, b) => rank(a) - rank(b) || b.counts.F - a.counts.F || a.order - b.order);
  }, [project, shown, s.statuses.codes]);
  const done = rows.filter((r) => r.counts.left === 0).length;
  const limit = 7;
  return (
    <div className="mon-card ins">
      <div className="mon-label">
        Suites
        {rows.length > 0 && (
          <span className="mon-muted small">
            {done} of {rows.length} done
          </span>
        )}
      </div>
      {rows.length === 0 ? (
        <div className="mon-muted">—</div>
      ) : (
        <ul className="mon-rank">
          {rows.slice(0, limit).map((row) => (
            <li key={row.key} title={row.title}>
              <div className="mon-rank-head">
                <span className="mon-rank-name">{row.label || "Tests"}</span>
                <span className={`mon-rank-value ${row.counts.F ? "bad" : ""}`}>
                  {row.counts.F > 0 ? `${row.counts.F} failed · ` : ""}
                  {row.total - row.counts.left}/{row.total}
                </span>
              </div>
              <div className="mon-rank-track stacked">
                {(["P", "F", "S"] as const).map((code) =>
                  row.counts[code] ? (
                    <div key={code} className={`role-${ROLE[code]} role-dot`} style={{ width: `${(row.counts[code] / row.total) * 100}%` }} />
                  ) : null,
                )}
              </div>
            </li>
          ))}
          {rows.length > limit && <li className="mon-muted small">+{rows.length - limit} more</li>}
        </ul>
      )}
    </div>
  );
}

/** Recent finished runs, oldest to newest: what each passed and failed. */
export function Trend({ s }: { s: Sections }) {
  const runs = useMemo(
    () =>
      s.history.entries
        .filter((entry): entry is HistoryEntry & { counts: NonNullable<HistoryEntry["counts"]> } => !entry.broken && entry.counts !== null)
        .slice(0, 24)
        .reverse(),
    [s.history.entries],
  );
  const tallest = Math.max(1, ...runs.map((r) => r.counts.passed + r.counts.failed + r.counts.skipped));
  const latest = runs[runs.length - 1];
  const rate = (r: (typeof runs)[number]) => {
    const decided = r.counts.passed + r.counts.failed;
    return decided ? Math.round((r.counts.passed / decided) * 100) : null;
  };
  // Compare with the last earlier run of the same size: a rerun of a few
  // failures between two full runs says nothing about the trend.
  const size = (r: (typeof runs)[number]) => r.counts.passed + r.counts.failed + r.counts.skipped;
  const before = latest ? runs.slice(0, -1).reverse().find((r) => size(r) === size(latest)) : undefined;
  const previous = before ? rate(before) : null;
  const current = latest ? rate(latest) : null;
  const delta = current !== null && previous !== null ? current - previous : null;
  return (
    <div className="mon-card ins">
      <div className="mon-label">
        Recent runs
        {delta !== null && delta !== 0 && (
          <span className={`mon-delta ${delta > 0 ? "up" : "down"}`}>
            {delta > 0 ? "▲" : "▼"} {Math.abs(delta)} pts
          </span>
        )}
      </div>
      {runs.length === 0 ? (
        <div className="mon-muted">Finished runs appear here.</div>
      ) : (
        <>
          <div className="mon-pace trend">
            {runs.map((r) => {
              const c = r.counts;
              return (
                <div
                  key={r.id}
                  className={`mon-bar ${r.id === s.run.viewedId ? "current" : ""}`}
                  title={`${r.startedMs ? clock(r.startedMs) : r.id} · ${c.passed} passed, ${c.failed} failed, ${c.skipped} skipped${r.elapsedMs ? ` · ${coarse(r.elapsedMs)}` : ""}${r.mergedFrom.length ? " · merged" : ""}`}
                >
                  <div className="role-skip role-dot" style={{ height: `${(c.skipped / tallest) * 100}%` }} />
                  <div className="role-fail role-dot" style={{ height: `${(c.failed / tallest) * 100}%` }} />
                  <div className="role-pass role-dot" style={{ height: `${(c.passed / tallest) * 100}%` }} />
                </div>
              );
            })}
          </div>
          <div className="mon-axis">
            <span>{plural(runs.length, "run")}</span>
            {current !== null && <span>last: {current}% passed</span>}
          </div>
        </>
      )}
    </div>
  );
}
