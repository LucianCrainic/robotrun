import { writeFileSync } from "node:fs";
import { expect, test } from "./app";

test("a deleted run does not stay checked", async ({ app, page }) => {
  app.recorded(8);
  app.recorded(9);
  await page.getByRole("tab", { name: /History/ }).click();
  await page.getByTitle("Scan the history again").click();
  const rows = page.locator(".hrow");
  await expect(rows).toHaveCount(2);
  await rows.first().locator(".check").click();
  await expect(page.getByText("1 run checked")).toBeVisible();
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: /Delete/ }).click();
  await expect(rows).toHaveCount(1);
  await expect(page.getByText("Check runs to merge or delete them")).toBeVisible();
});

test("the history works with the keyboard and names its controls", async ({ app, page }) => {
  app.recorded(8);
  app.recorded(9);
  await page.getByRole("tab", { name: /History/ }).click();
  await page.getByTitle("Scan the history again").click();
  await expect(page.locator(".hrow")).toHaveCount(2);
  const first = page.getByRole("checkbox", { name: /^Check the run of/ }).first();
  await first.focus();
  await page.keyboard.press("Space");
  await expect(first).toBeChecked();

  // On to the older run: its open button follows its check box.
  const older = page.locator(".hrow").nth(1);
  await older.getByRole("checkbox").focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await expect(older).toContainText("SHOWN");
});

test("the controls of the explorer have names", async ({ page }) => {
  const tree = page.getByRole("tree", { name: "Tests" });
  await expect(tree.getByRole("checkbox", { name: "Select Basic" })).toBeVisible();
  await expect(tree.getByRole("button", { name: /^(Expand|Collapse) Basic$/ })).toBeVisible();
});

test("the environment picker marks nothing while --python is in use", async ({ app, page }) => {
  await app.stop();
  await app.start(["--python", `${app.dir}/robot/robot`]);
  await page.goto(app.url);
  await page.locator(".titlebar .chip, header .chip").first().click();
  const path = page.getByRole("button", { name: /robot on PATH/ }).last();
  await expect(path).toBeVisible();
  await expect(path).not.toHaveClass(/\bon\b/);
});

test("a failed run without readable results does not claim that 0 tests failed", async ({ app, page }) => {
  app.recorded(8);
  const older = `${app.dir}/runs/run-20260101-080000-0001`;
  writeFileSync(`${older}/output.xml`, "<robot><suite");
  writeFileSync(
    `${older}/robotrun-run.toml`,
    `format = 1
start = "2026-01-01T08:00:00Z"
start_unix_ms = 1767254400000
exit_code = 1
verdict = "failed"
scope = "Whole project"
planned = []
command = "robot demo"
merged_from = []
pinned = false
`,
  );
  app.recorded(9);
  await page.getByRole("tab", { name: /History/ }).click();
  await page.getByTitle("Scan the history again").click();
  const row = page.locator(".hrow", { hasText: "FAILED" });
  await row.locator(".main").click();
  await expect(page.getByText(/Viewing the run from/)).toBeVisible();
  await expect(page.getByRole("heading", { name: "Run failed" })).toBeVisible();
  await expect(page.getByText("0 tests failed")).toBeHidden();
});
