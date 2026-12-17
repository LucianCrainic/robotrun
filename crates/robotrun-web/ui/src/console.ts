// Classifies Robot Framework console lines for display (the GPUI front-end's
// console.rs). The text itself is never changed; only how a line is drawn.
import type { Role } from "./store";

export type Row =
  | { kind: "rule"; heavy: boolean }
  | { kind: "stats"; total: string; passed: number; failed: number; skipped: number }
  | { kind: "artifact"; label: string; path: string }
  | { kind: "status"; name: string; doc: string; role: Role; suite: boolean }
  | { kind: "suite"; name: string; doc: string }
  | { kind: "running"; name: string; markers: string }
  | { kind: "message"; role: Role; text: string }
  | { kind: "stderr"; text: string }
  | { kind: "text"; text: string };

const STATS = /^(\d+) tests?, (\d+) passed, (\d+) failed(?:, (\d+) skipped)?\s*$/;
const STATUS = /^(.*?)\s*\|\s*(PASS|FAIL|SKIP)\s*\|\s*$/;
const ARTIFACT = /^(Output|Log|Report|XUnit|Debug):\s+(.+)$/;

function isRule(line: string): false | { heavy: boolean } {
  const trimmed = line.trim();
  if (trimmed.length < 10) return false;
  if (/^=+$/.test(trimmed)) return { heavy: true };
  if (/^-+$/.test(trimmed)) return { heavy: false };
  return false;
}

function splitDoc(text: string) {
  const at = text.indexOf(" :: ");
  return at < 0 ? { name: text.trimEnd(), doc: "" } : { name: text.slice(0, at).trimEnd(), doc: text.slice(at + 4).trim() };
}

const roleOf = (word: string): Role => (word === "PASS" ? "pass" : word === "FAIL" ? "fail" : "skip");

/** Rows for `lines` (`[stderr, text]`), then the unfinished `pending` line. */
export function classify(lines: [boolean, string][], pending: [boolean, string] | null): Row[] {
  const rows: Row[] = [];
  for (let i = 0; i < lines.length; i++) {
    const [stderr, text] = lines[i];
    if (stderr) {
      rows.push({ kind: "stderr", text });
      continue;
    }
    const rule = isRule(text);
    if (rule) {
      rows.push({ kind: "rule", heavy: rule.heavy });
      continue;
    }
    const stats = STATS.exec(text);
    if (stats) {
      rows.push({
        kind: "stats",
        total: stats[1],
        passed: Number(stats[2]),
        failed: Number(stats[3]),
        skipped: Number(stats[4] ?? 0),
      });
      continue;
    }
    const artifact = ARTIFACT.exec(text);
    if (artifact) {
      rows.push({ kind: "artifact", label: `${artifact[1]}:`, path: artifact[2].trim() });
      continue;
    }
    const status = STATUS.exec(text);
    if (status) {
      const next = lines[i + 1]?.[1] ?? "";
      rows.push({ kind: "status", ...splitDoc(status[1]), role: roleOf(status[2]), suite: STATS.test(next) });
      continue;
    }
    const previous = lines[i - 1]?.[1];
    if (text.trim() && previous !== undefined && isRule(previous) && (isRule(previous) as { heavy: boolean }).heavy) {
      rows.push({ kind: "suite", ...splitDoc(text) });
      continue;
    }
    const messageRole = messageAfterStatus(lines, i);
    if (messageRole && text.trim()) {
      rows.push({ kind: "message", role: messageRole, text });
      continue;
    }
    rows.push({ kind: "text", text });
  }
  if (pending && pending[1].trim()) {
    const [stderr, text] = pending;
    if (stderr) rows.push({ kind: "stderr", text });
    else {
      const match = /^(.*?)\s{2,}([.FS]*)\s*$/.exec(text);
      rows.push({ kind: "running", name: (match ? match[1] : text).trim(), markers: match ? match[2] : "" });
    }
  }
  return rows;
}

/** A plain line after a FAIL/SKIP status line is that test's message. */
function messageAfterStatus(lines: [boolean, string][], index: number): Role | null {
  for (let back = index - 1; back >= Math.max(0, index - 40); back--) {
    const [stderr, text] = lines[back];
    if (stderr) continue;
    if (isRule(text) || STATS.test(text)) return null;
    const status = STATUS.exec(text);
    if (status) return status[2] === "PASS" ? null : roleOf(status[2]);
  }
  return null;
}
