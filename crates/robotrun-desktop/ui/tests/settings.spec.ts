import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { expect, runAll, test } from "./app";

test("a list of choices looks like the app and works with the keyboard", async ({ page }) => {
  await page.getByRole("button", { name: "Run all" }).click();
  const choice = page.getByRole("button", { name: "Rerun failures: off" });
  await choice.focus();
  await page.keyboard.press("ArrowDown");
  const list = page.getByRole("listbox", { name: "Rerun failures" });
  await expect(list.getByRole("option", { name: "off" })).toBeFocused();
  // Escape closes the list, not the review behind it.
  await page.keyboard.press("Escape");
  await expect(list).toBeHidden();
  await expect(choice).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("t");
  await expect(list.getByRole("option", { name: "twice" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Rerun failures: twice" })).toBeFocused();
  // The system draws a <select> its own way (on Linux, unlike the app).
  await expect(page.locator("select")).toHaveCount(0);
});

test("every Robot option is listed, and one that is set goes to the next run", async ({ app, page }) => {
  await page.goto(`${app.url}#settings/robot`);
  await expect(page.locator("[id^=setting-option-]")).not.toHaveCount(0);
  expect(await page.locator("[id^=setting-option-]").count()).toBeGreaterThan(50);
  const filter = page.getByRole("textbox", { name: "Filter Robot Framework options" });
  await filter.fill("--dryrun");
  await page.getByRole("radiogroup", { name: "Dry run" }).getByRole("radio", { name: "On" }).click();
  await filter.fill("--consolewidth");
  await page.getByRole("textbox", { name: "Console width" }).fill("100");
  await page.keyboard.press("Enter");
  await filter.fill("--loglevel");
  await page.getByRole("button", { name: "Log level: Not set" }).click();
  await page.getByRole("option", { name: "DEBUG", exact: true }).click();
  // One that RobotRun manages says why and has no control.
  await filter.fill("--prerunmodifier");
  await expect(page.locator("#setting-option-prerunmodifier")).toContainText("Set by RobotRun");
  await filter.fill("");
  await page.getByRole("switch", { name: "Only changed options" }).click();
  await expect(page.locator("[id^=setting-option-]")).toHaveCount(3);
  await page.getByRole("button", { name: "Close settings" }).click();
  await page.getByRole("button", { name: "Run all" }).click();
  const review = page.getByRole("dialog");
  await expect(review).toContainText("--dryrun");
  await expect(review).toContainText("--consolewidth 100");
  await expect(review).toContainText("--loglevel DEBUG");
});

test("the settings search finds a Robot option by its name", async ({ app, page }) => {
  await page.goto(`${app.url}#settings/runs`);
  await page.getByRole("textbox", { name: "Search settings" }).fill("xunit");
  await page.getByRole("button", { name: "Open xUnit file" }).click();
  await expect(page.getByRole("textbox", { name: "xUnit file" })).toBeInViewport();
});

test("runs go to the chosen results folder, and back to the default one", async ({ app, page }) => {
  const chosen = join(app.dir, "my results");
  await page.goto(`${app.url}#settings/runs`);
  const folder = page.locator("#setting-resultsFolder");
  await folder.getByRole("textbox").fill(chosen);
  await page.keyboard.press("Enter");
  await expect(folder.getByRole("button", { name: "Use default" })).toBeVisible();
  await page.getByRole("button", { name: "Close settings" }).click();
  await runAll(page);
  await expect.poll(() => existsSync(chosen) && readdirSync(chosen).filter((name) => name.startsWith("run-")).length).toBe(1);
  expect(app.runs()).toEqual([]);
  app.crash(1);
  await expect(page.getByRole("button", { name: "Run all" })).toBeEnabled();
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await folder.getByRole("button", { name: "Use default" }).click();
  await expect(folder.getByRole("textbox")).toHaveValue(join(app.dir, "runs"));
});
