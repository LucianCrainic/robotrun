// The heat map's hover card for one test.
import type { ProjectView, Sections } from "../protocol";
import { coarse, duration, testRole } from "../store";

const WORDS = { pass: "Passed", fail: "Failed", skip: "Skipped", running: "Running", idle: "Not run" } as const;

export function TestTip({ project, s, test, now }: { project: ProjectView; s: Sections; test: number; now: number }) {
  const t = project.tests[test];
  const role = testRole(s, test);
  const result = s.results[test];
  const since = role === "running" ? s.run.runningSinceMs : null;
  const message = result?.message.trim();
  return (
    <>
      <div className="tip-title">{t.name}</div>
      <div className="tip-suite">{t.suite}</div>
      <div className="tip-meta">
        <span className={`pill role-${role}`}>{WORDS[role]}</span>
        {result?.elapsedMs != null && <span>{duration(result.elapsedMs)}</span>}
        {since != null && <span>for {coarse(Math.max(0, now - since))}</span>}
      </div>
      {message && <div className="tip-message">{message.length > 220 ? `${message.slice(0, 220)}…` : message}</div>}
    </>
  );
}
