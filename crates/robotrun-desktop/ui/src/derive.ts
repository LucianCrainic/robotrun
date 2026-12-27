// View derivations shared by several panels (the GUI's view_model.rs).
import { useEffect, useMemo, useState } from "react";
import type { HistoryEntry, ProjectView, Sections } from "./protocol";
import type { HeatGroup } from "./components/HeatMap";
import { type Role, testRole } from "./store";

/** The role and word the header pill and status bar show. */
export function phase(s: Sections): { role: Role; text: string } {
  const run = s.run;
  const rerun = run.rerunAttempt > 0 ? `Rerun ${run.rerunAttempt}/${run.rerunFailed}` : null;
  if (run.phase === "launching") return { role: "running", text: rerun ? `Starting ${rerun.toLowerCase()}` : "Starting" };
  if (run.active) return { role: "running", text: rerun ? `Running ${rerun.toLowerCase()}` : "Running" };
  switch (run.verdict) {
    case "passed":
      return { role: "pass", text: "Passed" };
    case "failed":
      return { role: "fail", text: "Failed" };
    case "cancelled":
      return { role: "skip", text: "Cancelled" };
    case "error":
      return { role: "fail", text: "Error" };
    default:
      return { role: "idle", text: "Ready" };
  }
}

/** A clock that ticks while `active`. */
export function useNow(active: boolean, every = 200) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!active) return;
    const id = setInterval(() => setNow(Date.now()), every);
    return () => clearInterval(id);
  }, [active, every]);
  return now;
}

export function elapsedMs(s: Sections, now: number) {
  if (s.run.active && s.run.startedAtMs) return Math.max(0, now - s.run.startedAtMs);
  // A history run shown from disk: its recorded duration.
  const viewed = !s.run.viewingActive ? viewedEntry(s) : null;
  return viewed?.elapsedMs ?? s.run.elapsedMs;
}

export function viewedEntry(s: Sections): HistoryEntry | null {
  return s.run.viewedId ? (s.history.entries.find((e) => e.id === s.run.viewedId) ?? null) : null;
}

/** The newest run that can be shown. */
export function latestEntry(s: Sections): HistoryEntry | null {
  return s.history.entries.find((e) => !e.broken && !e.live) ?? null;
}

/** Viewing a history run other than the newest readable one. */
export function viewingOlder(s: Sections): HistoryEntry | null {
  if (s.run.active) return null;
  const viewed = viewedEntry(s);
  const latest = latestEntry(s);
  return viewed && latest && viewed.id !== latest.id ? viewed : null;
}

/** Whether "Reset results" has anything to clear: a run's results are shown
 * and none is running (resetting deletes nothing; History keeps every run). */
export function canResetResults(s: Sections) {
  return !s.run.active && !s.run.resultsReset && s.run.viewedId !== null;
}

/** The tests the shown run planned, in project (execution) order. */
export function tiles(project: ProjectView, s: Sections): number[] {
  // A reset clears the results shown before it, never a run started after it:
  // the core keeps the flag until that run ends.
  if (s.run.resultsReset && !s.run.active) return [];
  if (s.plan.planned.length > 0 && (s.run.active || s.run.viewingActive || !s.run.viewedId)) {
    return s.plan.planned;
  }
  const viewed = viewedEntry(s);
  if (viewed) {
    // A history run: the tests it has results for.
    const withResults = Object.keys(s.results).map(Number);
    if (withResults.length > 0) return withResults.sort((a, b) => a - b);
  }
  if (s.plan.planned.length > 0) return s.plan.planned;
  return project.tests.map((_, i) => i).filter((i) => s.statuses.codes[i] !== ".");
}

export interface Failure {
  test: number;
  message: string;
}

/** Failed tests of the shown run, with their messages. */
export function failures(project: ProjectView, s: Sections): Failure[] {
  const out: Failure[] = [];
  for (let test = 0; test < project.tests.length; test++) {
    if (s.statuses.codes[test] === "F") {
      out.push({ test, message: s.results[test]?.message ?? "" });
    }
  }
  return out;
}

export function countRoles(s: Sections, tests: number[]) {
  const counts = { pass: 0, fail: 0, skip: 0, running: 0, idle: 0 };
  for (const test of tests) counts[testRole(s, test)]++;
  return counts;
}

/** Robot's suite long names share a root prefix; drop it for display. */
export function shortSuite(longName: string, root: string) {
  return longName.startsWith(`${root}.`) ? longName.slice(root.length + 1) : longName;
}

export function artifactUrl(id: string, file: string) {
  return `/runs/${encodeURIComponent(id)}/${file}`;
}

/** The shown run's tests, memoised on what they depend on: the dashboard
 * and the monitor re-render with every tick, the heat map only when this
 * list or the statuses change. */
export function useTiles(project: ProjectView, s: Sections): number[] {
  const fallback = s.plan.planned.length > 0 || s.run.viewedId ? null : s.statuses.codes;
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => tiles(project, s), [
    project,
    s.plan,
    s.results,
    s.run.viewedId,
    s.run.active,
    s.run.viewingActive,
    s.run.resultsReset,
    fallback,
  ]);
}

/** Tests grouped by suite file, in execution order. */
export function familiesOf(project: ProjectView, tests: number[]): HeatGroup[] {
  const root = project.suites[0]?.longName.split(".")[0] ?? "";
  const bySuite = new Map<string, number[]>();
  for (const test of tests) {
    const suite = project.tests[test].suite;
    let list = bySuite.get(suite);
    if (!list) bySuite.set(suite, (list = []));
    list.push(test);
  }
  const paths = new Map(project.suites.map((suite) => [suite.longName, suite.path]));
  return [...bySuite.entries()].map(([suite, list]) => ({
    key: suite,
    label: shortSuite(suite, root),
    title: paths.get(suite),
    tests: list,
  }));
}

export interface Finish {
  test: number;
  code: "P" | "F" | "S";
  at: number;
}

/** When each test of the shown run finished: the live timeline while it is
 * the live run, else the recorded results' start + duration. */
export function finishes(s: Sections): Finish[] {
  const live = s.run.active || s.run.viewingActive || !s.run.viewedId;
  if (live && s.timeline.events.length > 0) {
    return s.timeline.events.map(([test, code, at]) => ({ test, code, at }));
  }
  const out: Finish[] = [];
  for (const [key, result] of Object.entries(s.results)) {
    if (!result.start) continue;
    const start = Date.parse(result.start);
    if (Number.isNaN(start)) continue;
    const code = result.status === "pass" ? "P" : result.status === "fail" ? "F" : "S";
    out.push({ test: Number(key), code, at: start + (result.elapsedMs ?? 0) });
  }
  return out.sort((a, b) => a.at - b.at);
}

/** Wall-clock time the run is expected to end, from its pace so far. */
export function estimate(s: Sections, elapsed: number, now: number) {
  const done = s.run.passed + s.run.failed + s.run.skipped;
  const remaining = Math.max(0, s.run.planned - done);
  if (!s.run.active || done === 0 || remaining === 0 || elapsed <= 0) return null;
  const left = (elapsed / done) * remaining;
  return { left, at: now + left, perMinute: (done / elapsed) * 60_000 };
}
