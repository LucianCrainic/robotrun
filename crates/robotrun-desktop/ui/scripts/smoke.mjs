// End-to-end smoke test against a running robotrun-web, over its WebSocket:
// run a suite, switch projects and back, run again, and check the console,
// the statuses and the history at each step.
//
//   robotrun-web examples/demo --python .env/bin/python &
//   node crates/robotrun-desktop/ui/scripts/smoke.mjs [port] [other-project]
//
// The first project must be fast (examples/demo); the other one is only
// opened, never run.
const port = process.argv[2] ?? "7878";
const other = process.argv[3];
const ws = new WebSocket(`ws://127.0.0.1:${port}/ws`);

let project = null;
let pending = null;
let s = null;
let log = { epoch: -1, lines: [] };
const toasts = [];
const waiters = [];

ws.onmessage = (event) => {
  const m = JSON.parse(event.data);
  if (m.type === "project") pending = m.project;
  else if (m.type === "state" && m.full) {
    if (pending) [project, pending] = [pending, null];
    s = m.sections;
  } else if (m.type === "state") s = { ...s, ...m.sections };
  else if (m.type === "log") {
    if (m.epoch !== log.epoch) log = { epoch: m.epoch, lines: [] };
    const end = log.lines.length;
    if (m.from <= end) log.lines.push(...m.lines.slice(end - m.from));
  } else if (m.type === "toast") toasts.push(m);
  for (const w of [...waiters]) if (w.test()) (waiters.splice(waiters.indexOf(w), 1), w.done());
};

const until = (what, test, ms = 30000) =>
  new Promise((done, fail) => {
    if (test()) return done();
    const timer = setTimeout(() => fail(new Error(`timed out waiting for ${what}`)), ms);
    waiters.push({ test, done: () => (clearTimeout(timer), done()) });
  });
const command = (c) => ws.send(JSON.stringify({ type: "command", command: c }));
const send = (m) => ws.send(JSON.stringify(m));
let failures = 0;
const check = (ok, what) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) failures++;
};

async function runAll() {
  const runs = s.history.entries.length;
  command({ kind: "selectAllMatching" });
  command({ kind: "reviewSelection" });
  await until("the review", () => s.dialogs.review);
  check(s.dialogs.review.ok, `review plans ${s.dialogs.review.tests} tests`);
  command({ kind: "confirmRun" });
  await until("the run to start", () => s.run.active);
  await until("the run to finish", () => !s.run.active && s.history.entries.length > runs, 60000);
  const r = s.run;
  check(r.passed + r.failed + r.skipped === project.tests.length, `ran every test: ✓${r.passed} ✗${r.failed} ↷${r.skipped}`);
  check(r.artifacts?.log === true, `log.html of ${r.artifacts?.id} exists`);
  const res = await fetch(`http://127.0.0.1:${port}/runs/${r.artifacts.id}/log.html`);
  check(res.ok && (await res.text()).includes("<html"), "log.html is served");
  const escape = await fetch(`http://127.0.0.1:${port}/runs/${r.artifacts.id}/..%2F..%2Fsecret`);
  check(escape.status === 404, "artifact paths cannot leave the run directory");
}

ws.onopen = async () => {
  try {
    await until("the first state", () => project && s);
    console.log(`connected: ${project.name}, ${project.tests.length} tests`);
    await runAll();
    const first = log.lines.length;
    check(first > 0 && log.lines.some(([, l]) => /\| (PASS|FAIL) \|/.test(l)), `console holds the run (${first} lines)`);

    if (other) {
      const home = project.root;
      const epoch = log.epoch;
      send({ type: "openProject", path: other });
      await until("the other project", () => project.root !== home);
      // The new project's (empty) console follows the project message.
      const emptied = () => log.lines.length === 0 || log.epoch !== epoch;
      const clean = await until("the other project's console", emptied, 3000).then(() => true, () => false);
      check(clean, `${project.name}: no output carried over`);
      send({ type: "openProject", path: home });
      await until("the first project again", () => project.root === home);
      await runAll();
      const fresh = log.lines.filter(([, l]) => /^={10,}$/.test(l.trim())).length;
      check(log.lines.length <= first + 2 && fresh <= first, `console after switching back holds only the new run (${log.lines.length} lines)`);
    }
    const cross = await fetch(`http://127.0.0.1:${port}/api/health`, { headers: { Origin: "http://evil.example" } });
    check(cross.status === 403, "cross-origin requests are refused");
  } catch (error) {
    console.log(`FAIL ${error.message}`);
    failures++;
  }
  console.log(failures ? `${failures} check(s) failed` : "all checks passed");
  process.exit(failures ? 1 : 0);
};
