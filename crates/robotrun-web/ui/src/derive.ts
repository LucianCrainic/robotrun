// View derivations shared by several panels (the GUI's view_model.rs).
import { useEffect, useState } from "react";
import type { HistoryEntry, ProjectView, Sections } from "./protocol";
import { type Role, testRole } from "./store";

/** The role and word the header pill and status bar show. */
export function phase(s: Sections): { role: Role; text: string } {
  const run = s.run;
  if (run.phase === "launching") return { role: "running", text: "Starting" };
  if (run.active) return { role: "running", text: "Running" };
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

/** Viewing a history run other than the newest readable one. */
export function viewingOlder(s: Sections): HistoryEntry | null {
  if (s.run.active) return null;
  const viewed = viewedEntry(s);
  const latest = s.history.entries.find((e) => !e.broken);
  return viewed && latest && viewed.id !== latest.id ? viewed : null;
}

/** The tests the shown run planned, in project (execution) order. */
export function tiles(project: ProjectView, s: Sections): number[] {
  if (s.run.resultsReset) return [];
  if (s.statuses.planned.length > 0 && (s.run.active || s.run.viewingActive || !s.run.viewedId)) {
    return s.statuses.planned;
  }
  const viewed = viewedEntry(s);
  if (viewed) {
    // A history run: the tests it has results for.
    const withResults = Object.keys(s.results).map(Number);
    if (withResults.length > 0) return withResults.sort((a, b) => a - b);
  }
  if (s.statuses.planned.length > 0) return s.statuses.planned;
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
