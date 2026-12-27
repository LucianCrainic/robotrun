// Each test gets its own robotrun-web, with its own home directory, test suite
// and run history in a temporary folder. `robot` is a stand-in script, so the
// tests need no Python and decide themselves when and how a run ends.
import { type ChildProcess, spawn } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { expect, type Page, test as base } from "@playwright/test";

const BINARY = process.env.ROBOTRUN_WEB_BINARY ?? resolve(import.meta.dirname, "../../../../target/debug/robotrun-web");

/** Reports `console`, then runs until `end` is written (or its folder goes). */
const ROBOT = `#!/bin/sh
if [ "$1" = "--version" ]; then echo 'Robot Framework 7.5.1 (Python 3.12.0 on linux)'; exit 251; fi
cd "$(dirname "$0")" || exit 252
cat console
while [ -d . ] && [ ! -f end ]; do sleep 0.05; done
exit "$(cat end)"
`;

const RULE = "=".repeat(60);

export class App {
  readonly dir = realpathSync(mkdtempSync(join(tmpdir(), "robotrun-ui-")));
  url = "";
  private server: ChildProcess | null = null;
  private stopped: Promise<unknown> = Promise.resolve();

  constructor() {
    for (const dir of ["home", "robot", "demo"]) mkdirSync(join(this.dir, dir));
    writeFileSync(join(this.dir, "robot/robot"), ROBOT);
    chmodSync(join(this.dir, "robot/robot"), 0o755);
    writeFileSync(
      join(this.dir, "demo/basic.robot"),
      "*** Test Cases ***\nFirst\n    No Operation\nSecond\n    No Operation\nThird\n    No Operation\n",
    );
    this.reports({});
  }

  /** What the next run prints: a line per finished test. */
  reports(tests: Record<string, "PASS" | "FAIL" | "SKIP">) {
    const lines = Object.entries(tests).map(([name, status]) => `${name.padEnd(50)}| ${status} |\n${"-".repeat(60)}`);
    const suites = ["Demo", "Demo.Basic"].flatMap((name) => [RULE, name]);
    writeFileSync(join(this.dir, "robot/console"), `${[...suites, RULE, ...lines].join("\n")}\n`);
    rmSync(join(this.dir, "robot/end"), { force: true });
  }

  /** Ends the active run with this exit code, without an output.xml: a crash. */
  crash(code: number) {
    writeFileSync(join(this.dir, "robot/end"), String(code));
  }

  /** The run directories: one per run that was started. */
  runs() {
    try {
      return readdirSync(join(this.dir, "runs")).filter((name) => name.startsWith("run-"));
    } catch {
      return [];
    }
  }

  /** A run that passed on 1 January 2026 at this hour, as Robot leaves it. */
  recorded(hour: number) {
    const at = `2026-01-01T${String(hour).padStart(2, "0")}:00:00.000000`;
    const status = `<status status="PASS" start="${at}" elapsed="0.1"/>`;
    const tests = ["First", "Second", "Third"].map((name, i) => `<test id="s1-s1-t${i + 1}" name="${name}">${status}</test>`);
    const source = join(this.dir, "demo");
    const dir = join(this.dir, `runs/run-20260101-${String(hour).padStart(2, "0")}0000-0001`);
    mkdirSync(dir, { recursive: true });
    writeFileSync(
      join(dir, "output.xml"),
      `<?xml version="1.0" encoding="UTF-8"?>
<robot generator="Robot 7.5.1 (Python 3.12.0 on linux)" generated="${at}" rpa="false" schemaversion="5">
<suite id="s1" name="Demo" source="${source}"><suite id="s1-s1" name="Basic" source="${source}/basic.robot">${tests.join("")}${status}</suite>${status}</suite>
<statistics><total/><tag/><suite/></statistics><errors/></robot>
`,
    );
    const time = new Date(at.slice(0, 19));
    utimesSync(join(dir, "output.xml"), time, time);
  }

  /** `engine`: what starts Robot, the stand-in unless a test says otherwise. */
  async start(engine = ["--robot", join(this.dir, "robot/robot")]) {
    const home = join(this.dir, "home");
    const port = this.url ? new URL(this.url).port : "0";
    const args = [join(this.dir, "demo"), "--port", port, ...engine];
    const server = spawn(BINARY, [...args, "--output-dir", join(this.dir, "runs")], {
      env: {
        PATH: process.env.PATH,
        HOME: home,
        XDG_CONFIG_HOME: join(home, "config"),
        XDG_STATE_HOME: join(home, "state"),
        XDG_DATA_HOME: join(home, "data"),
        XDG_CACHE_HOME: join(home, "cache"),
      },
      stdio: ["ignore", "ignore", "pipe"],
    });
    this.server = server;
    this.stopped = new Promise((done) => server.once("close", done));
    this.url = await new Promise<string>((found, fail) => {
      let output = "";
      server.once("error", fail);
      server.once("close", () => fail(new Error(`robotrun-web ended: ${output}`)));
      server.stderr!.on("data", (data: Buffer) => {
        output += data;
        const url = /serving (http:\/\/\S+)/.exec(output)?.[1];
        if (url) found(url);
      });
    });
  }

  async stop() {
    this.server?.kill("SIGINT");
    await this.stopped;
  }
}

/** Runs every test, confirming the review as a person does: once it shows. */
export async function runAll(page: Page) {
  await page.getByRole("button", { name: "Run all" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+Enter");
}

export const test = base.extend<{ app: App; page: Page }>({
  app: async ({}, use) => {
    const app = new App();
    await app.start();
    await use(app);
    // Stopping the server leaves a run going: end it first.
    app.crash(1);
    await app.stop();
    rmSync(app.dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
  },
  page: async ({ app, page }, use) => {
    await page.goto(app.url);
    await use(page);
  },
});
export { expect };
