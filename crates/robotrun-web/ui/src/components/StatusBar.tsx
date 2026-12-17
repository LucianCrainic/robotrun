import { TriangleAlert, Wifi } from "lucide-react";
import { elapsedMs, phase, useNow } from "../derive";
import { duration, plural, useStore } from "../store";

export function StatusBar() {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const notice = useStore((s) => s.notice);
  const now = useNow(s.run.active, 500);
  const { role, text } = phase(s);
  const run = s.run;
  return (
    <div className="statusbar">
      <span className={`role-${role} role-fg`} style={{ display: "flex", alignItems: "center", gap: 6, fontWeight: 600 }}>
        <span className={`dot sm role-dot ${run.active ? "pulse" : ""}`} />
        {text}
      </span>
      <span className="mono">
        ✓ {run.passed} ✗ {run.failed} ↷ {run.skipped} / {run.planned} · {duration(elapsedMs(s, now))}
      </span>
      <span className={`notice ${notice?.error ? "error" : ""}`} title={notice?.text}>
        {notice?.text ?? ""}
      </span>
      {project.warnings.length > 0 && (
        <span className="chip warn" title={project.warnings.join("\n")}>
          <TriangleAlert size={11} /> {plural(project.warnings.length, "warning")}
        </span>
      )}
      <span>
        {plural(project.tests.length, "test")} · {plural(project.suites.length, "suite")}
      </span>
      <span title="Connected to robotrun-web" style={{ display: "flex", color: "var(--pass)" }}>
        <Wifi size={12} />
      </span>
    </div>
  );
}
