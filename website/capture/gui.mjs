// Takes the website's pictures and the monitor's film of the desktop app's UI on
// the demo project, in the light and the dark theme.
//
//   node gui.mjs ROBOTRUN_WEB_BINARY PROJECT HOME OUT_DIR
//
// Uses the Playwright of crates/robotrun-desktop (run `pnpm install` there and
// here), the installed Chrome and ffmpeg. Both themes watch the same run in separate pages.
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import sharp from "sharp";

const require = createRequire(resolve(import.meta.dirname, "../../crates/robotrun-desktop/package.json"));
const { chromium } = require("@playwright/test");
const [binary, project, home, out] = process.argv.slice(2);
if (!out) throw new Error("usage: node gui.mjs ROBOTRUN_WEB_BINARY PROJECT HOME OUT_DIR");
const FILM_SPEED = 2;
const THEMES = ["light", "dark"];
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
mkdirSync(out, { recursive: true });

/** `pace` multiplies how long each demo test takes. */
async function serve(pace) {
  mkdirSync(join(home, ".config/robotrun"), { recursive: true });
  writeFileSync(join(home, ".config/robotrun/config.toml"), `[robot]\nvariables = ["PACE:${pace}"]\n`);
  const server = spawn(binary, [project, "--port", "0"], {
    env: { PATH: process.env.PATH, HOME: home, LANG: "en_US.UTF-8" },
    stdio: ["ignore", "ignore", "pipe"],
  });
  process.once("exit", () => server.kill("SIGINT"));
  const url = await new Promise((found) => {
    let text = "";
    server.stderr.on("data", (data) => {
      text += data;
      const match = text.match(/http:\/\/127\.0\.0\.1:\d+/);
      if (match) found(match[0]);
    });
  });
  const stopped = new Promise((done) => server.once("close", done));
  return { url, stop: () => (server.kill("SIGINT"), stopped) };
}

const browser = await chromium.launch({ channel: "chrome" });
const open = async (url, colorScheme, size, deviceScaleFactor) => {
  const page = await browser.newPage({ viewport: size, colorScheme, deviceScaleFactor });
  page.setDefaultTimeout(8000);
  await page.goto(url);
  await sleep(1500);
  return page;
};
const button = (page, name) => page.getByRole("button", { name, exact: true }).first();
const tab = (page, name) => page.getByRole("tab", { name: new RegExp(`^${name}`) }).click();
async function run(page, start) {
  await start();
  await sleep(300);
  await page.keyboard.press("Meta+Enter");
  await sleep(700);
}
async function finished(page) {
  while (await button(page, "Stop").isEnabled()) await sleep(200);
  await sleep(600);
}
/** The next full run fails its flaky tests again. */
const forget = () => rmSync(join(project, ".state"), { recursive: true, force: true });

// Earlier runs, for History and the monitor's trend.
forget();
let server = await serve(0.05);
let page = await open(server.url, "dark", { width: 1440, height: 900 }, 1);
for (let i = 0; i < 3; i++) {
  await run(page, () => page.keyboard.press("Meta+Shift+A"));
  await finished(page);
}
await page.close();
await server.stop();
forget();

server = await serve(1);
const pages = {};
const films = {};
await Promise.all(
  THEMES.map(async (theme) => {
    pages[theme] = await open(server.url, theme, { width: 1440, height: 900 }, 2);
    films[theme] = await open(`${server.url}/#monitor`, theme, { width: 1280, height: 800 }, 1.5);
  }),
);
const webp = (image, to) => sharp(image).webp({ quality: 88 }).toFile(to);
const each = (work) => Promise.all(THEMES.map((theme) => work(pages[theme], theme)));
const shoot = (name) =>
  each(async (page, theme) => {
    await webp(await page.screenshot(), join(out, `${name}-${theme}.webp`));
  });

let filming = true;
async function film(theme) {
  const dir = join(out, `frames-${theme}`);
  mkdirSync(dir, { recursive: true });
  const frames = [];
  while (filming) {
    const at = Date.now();
    const file = join(dir, `${String(frames.length).padStart(4, "0")}.jpg`);
    await films[theme].screenshot({ path: file, type: "jpeg", quality: 92 });
    frames.push([at, file]);
    await sleep(Math.max(0, 125 - (Date.now() - at)));
  }
  const list = frames.map(([at, file], i) => {
    const next = frames[i + 1]?.[0] ?? at + 2000 * FILM_SPEED;
    return `file '${resolve(file)}'\nduration ${((next - at) / 1000 / FILM_SPEED).toFixed(3)}`;
  });
  writeFileSync(join(dir, "list.txt"), `${list.join("\n")}\n`);
  execFileSync("ffmpeg", [
    "-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", join(dir, "list.txt"),
    "-vf", "fps=20,format=yuv420p", "-c:v", "libx264", "-preset", "slow", "-crf", "24", "-movflags", "+faststart",
    join(out, `monitor-${theme}.mp4`),
  ]);
  // The poster: the run a bit past halfway.
  await webp(frames[Math.floor(frames.length * 0.6)][1], join(out, `monitor-${theme}.webp`));
  for (const [, file] of frames) rmSync(file);
  return frames.length;
}

const main = pages.dark;
await run(main, () => main.keyboard.press("Meta+Shift+A"));
const filmed = THEMES.map(film);
await each((page) => tab(page, "Console"));
await sleep(21000);
await shoot("running");
await finished(main);
await sleep(2500);
filming = false;
console.log("film frames", await Promise.all(filmed));

await each((page) => tab(page, "Results"));
await sleep(400);
await shoot("failed");
await run(main, () => button(main, "Rerun failed").click());
await finished(main);
await each(async (page) => {
  await tab(page, "History");
  await sleep(300);
  await page.locator(".hrow .check").nth(0).click();
  await page.locator(".hrow .check").nth(1).click();
  await sleep(300);
});
await shoot("history");
await main.getByRole("button", { name: /^Merge/ }).first().click();
await sleep(500);
await main.keyboard.press("Meta+Enter");
await sleep(3000);
await finished(main);
await shoot("merged");
await each((page) => page.keyboard.press("Meta+,"));
await sleep(700);
await each((page) => page.getByText("Themes", { exact: true }).first().click());
await sleep(500);
await shoot("themes");
await browser.close();
await server.stop();
process.exit(0);
