import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "./app";

test("the suite form keeps what was typed until it is saved", async ({ app, page }) => {
  await page.getByTitle("Switch test suites").click();
  await page.getByRole("menuitem", { name: "Add a test suite" }).click();
  const folder = page.getByLabel("Suite folder");
  const name = page.getByLabel("Name");
  const typo = join(app.dir, "dmeo");
  await folder.fill(typo);
  await name.fill("My tests");

  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("does not exist");
  await expect(folder).toHaveValue(typo);
  await expect(name).toHaveValue("My tests");

  // A click beside the form is not "throw it away".
  await page.mouse.click(5, 400);
  await expect(name).toHaveValue("My tests");

  await name.focus();
  await app.stop();
  await expect(page.getByText("Reconnecting to RobotRun…")).toBeVisible();
  await app.start();
  await expect(page.getByText("Reconnecting to RobotRun…")).toBeHidden();
  await expect(folder).toHaveValue(typo);
  await expect(name).toHaveValue("My tests");
  await expect(name).toBeFocused();

  await folder.fill(join(app.dir, "demo"));
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(page.getByTitle("Switch test suites")).toHaveText("My tests");
});

test("a suite that cannot be opened leaves the open one in the title bar", async ({ app, page }) => {
  mkdirSync(join(app.dir, "empty"));
  const suites = page.getByTitle("Switch test suites");
  await expect(suites).toHaveText("demo");
  await suites.click();
  await page.getByRole("menuitem", { name: "Add a test suite" }).click();
  await page.getByLabel("Suite folder").fill(join(app.dir, "empty"));
  await page.getByRole("button", { name: "Save and open" }).click();
  await expect(page.getByText(/Cannot open empty/).first()).toBeVisible();
  await expect(suites).toHaveText("demo");
});
