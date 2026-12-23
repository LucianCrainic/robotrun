// Classifies Robot Framework console lines for display. The text itself is
// never changed; only how a line is drawn.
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

type Line = [stderr: boolean, text: string];

/** How many rows the console shows: one per line, then the unfinished
 * `pending` line unless it is blank. */
export function rowCount(lines: Line[], pending: Line | null): number {
  return lines.length + (pending?.[1].trim() ? 1 : 0);
}

/** The row at `index` (below `rowCount`). Only the rows on screen are asked
 * for: classifying the whole buffer with every batch of output kept the main
 * thread busy for as long as a chatty run printed. */
export function rowAt(lines: Line[], pending: Line | null, index: number): Row {
  if (index < lines.length) return classify(lines, index);
  const [stderr, text] = pending!;
  if (stderr) return { kind: "stderr", text };
  const match = /^(.*?)\s{2,}([.FS]*)\s*$/.exec(text);
  return { kind: "running", name: (match ? match[1] : text).trim(), markers: match ? match[2] : "" };
}

function classify(lines: Line[], index: number): Row {
  const [stderr, text] = lines[index];
  if (stderr) return { kind: "stderr", text };
  const rule = isRule(text);
  if (rule) return { kind: "rule", heavy: rule.heavy };
  const stats = STATS.exec(text);
  if (stats) {
    return {
      kind: "stats",
      total: stats[1],
      passed: Number(stats[2]),
      failed: Number(stats[3]),
      skipped: Number(stats[4] ?? 0),
    };
  }
  const artifact = ARTIFACT.exec(text);
  if (artifact) return { kind: "artifact", label: `${artifact[1]}:`, path: artifact[2].trim() };
  const status = STATUS.exec(text);
  if (status) {
    const next = lines[index + 1]?.[1] ?? "";
    return { kind: "status", ...splitDoc(status[1]), role: roleOf(status[2]), suite: STATS.test(next) };
  }
  if (text.trim()) {
    const previous = index > 0 && isRule(lines[index - 1][1]);
    if (previous && previous.heavy) return { kind: "suite", ...splitDoc(text) };
    const role = messageAfterStatus(lines, index);
    if (role) return { kind: "message", role, text };
  }
  return { kind: "text", text };
}

/** A plain line after a FAIL/SKIP status line is that test's message. */
function messageAfterStatus(lines: Line[], index: number): Role | null {
  for (let back = index - 1; back >= Math.max(0, index - 40); back--) {
    const [stderr, text] = lines[back];
    if (stderr) continue;
    if (isRule(text) || STATS.test(text)) return null;
    const status = STATUS.exec(text);
    if (status) return status[2] === "PASS" ? null : roleOf(status[2]);
  }
  return null;
}
