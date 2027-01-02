import type { Sections } from "../protocol";

const ROLES = { P: "pass", F: "fail", S: "skip" } as const;

/** How far the shown run is, each part in the colour of the tests that ran
 * there: a failure stays where it happened. */
export function ProgressBar({ run, className }: { run: Sections["run"]; className: string }) {
  const { cells, parts } = run.bar;
  return (
    <div className={className}>
      {parts.map(([code, count], index) => (
        // A run only adds parts at the end, so an index is a stable key.
        <div key={index} className={`role-${ROLES[code]} role-dot`} style={{ width: `${(count / cells) * 100}%` }} />
      ))}
      {run.active && run.passed + run.failed + run.skipped < run.planned && <div className="edge" />}
    </div>
  );
}
