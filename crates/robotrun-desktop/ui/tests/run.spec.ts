import { rmSync } from "node:fs";
import { expect, runAll, test } from "./app";

test("the dashboard leaves skipped tests out of the pass rate, as Monitor does", async ({ app, page }) => {
  app.reports({ First: "PASS", Second: "FAIL", Third: "SKIP" });
  await runAll(page);
  await expect(page.getByText("3 of 3 tests finished")).toBeVisible();
  await expect(page.getByText("50% pass rate")).toBeVisible();
});

test("a run whose tests are done does not wait for the first one", async ({ app, page }) => {
  app.reports({ First: "PASS", Second: "PASS", Third: "PASS" });
  await runAll(page);
  await expect(page.getByText("3 of 3 tests finished")).toBeVisible();
  await expect(page.getByText("Waiting for the first test…")).toBeHidden();
  await expect(page.getByText("Robot is writing the results…")).toBeVisible();
});

test("the console says why Robot did not start", async ({ app, page }) => {
  rmSync(`${app.dir}/robot/robot`);
  await runAll(page);
  await expect(page.getByText("Execution error").first()).toBeVisible();
  await page.getByRole("tab", { name: /Console/ }).click();
  await expect(page.getByRole("tabpanel").or(page.locator(".console, .empty"))).toContainText([/robot\/robot/]);
});

test("the monitor's panels do not overlap in the smallest window", async ({ app, page }) => {
  app.reports({ First: "PASS", Second: "FAIL" });
  await runAll(page);
  await page.setViewportSize({ width: 1040, height: 640 });
  await expect(page.getByText("2 of 3 tests finished")).toBeVisible();
  await page.getByTitle(/^Monitor mode/).click();
  const map = page.locator(".mon-map");
  const side = page.locator(".mon-side");
  await expect(side).toBeVisible();
  // It fades in, and the map takes its size a frame later.
  await expect(async () => {
    const [above, below] = [(await map.boundingBox())!, (await side.boundingBox())!];
    expect(below.y).toBeGreaterThanOrEqual(above.y + above.height);
  }).toPass({ timeout: 3000 });
});

test("the monitor's side panels keep their content in a short window", async ({ app, page }) => {
  app.reports({ First: "PASS", Second: "FAIL" });
  await runAll(page);
  await page.setViewportSize({ width: 1300, height: 640 });
  await expect(page.getByText("2 of 3 tests finished")).toBeVisible();
  await page.getByTitle(/^Monitor mode/).click();
  const cards = page.locator(".mon-side > .mon-card");
  await expect(cards.first()).toBeVisible();
  const spilling = await cards.evaluateAll((all) =>
    all.filter((card) => card.scrollHeight > card.clientHeight + 1).map((card) => card.textContent),
  );
  expect(spilling).toEqual([]);
});

test("the progress bar keeps a failure where it happened", async ({ app, page }) => {
  app.reports({ First: "PASS", Second: "FAIL", Third: "PASS" });
  await runAll(page);
  await expect(page.getByText("3 of 3 tests finished")).toBeVisible();
  const order = (bar: string) =>
    page.locator(`${bar} > .role-dot`).evaluateAll((parts) => parts.map((part) => /role-(pass|fail|skip)/.exec(part.className)?.[1]));
  expect(await order(".progress")).toEqual(["pass", "fail", "pass"]);
  await page.getByTitle(/^Monitor mode/).click();
  await expect(page.locator(".mon-progress")).toBeVisible();
  expect(await order(".mon-progress")).toEqual(["pass", "fail", "pass"]);
});
