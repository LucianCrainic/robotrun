import { expect, runAll, test } from "./app";

test("the monitor never hides the dialog that a shortcut confirms", async ({ app, page }) => {
  const monitor = page.locator(".monitor");
  const dialog = page.getByRole("dialog");
  await page.getByRole("button", { name: "Run all" }).click();
  await expect(dialog).toBeVisible();
  // M belongs to the workspace, which is behind the dialog.
  await page.keyboard.press("m");
  await expect(monitor).toBeHidden();
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();

  // In the monitor, the shortcuts show the dialogs they open.
  await page.keyboard.press("m");
  await expect(monitor).toBeVisible();
  await page.keyboard.press("ControlOrMeta+Shift+a");
  await expect(dialog).toContainText("Run the whole project");
  expect(app.runs()).toEqual([]);
  // Escape closes the dialog, not the monitor behind it.
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(monitor).toBeVisible();

  await page.keyboard.press("ControlOrMeta+Shift+a");
  await expect(dialog).toBeVisible();
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect(monitor).toContainText("Running");
  await expect.poll(() => app.runs().length).toBe(1);
  await page.keyboard.press("ControlOrMeta+.");
  await expect(dialog).toContainText("Stop the active run?");
  await page.keyboard.press("Enter");
  await expect(monitor).toContainText("Run cancelled");
});

test("no run is reviewed or started behind another dialog", async ({ app, page }) => {
  await runAll(page);
  await expect.poll(() => app.runs().length).toBe(1);
  app.crash(1);
  await expect(page.getByText("Execution error").first()).toBeVisible();

  await page.getByRole("tab", { name: "History" }).click();
  await page.locator(".hrow .check").click();
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Delete 1 run?");
  for (const keys of ["ControlOrMeta+Shift+a", "ControlOrMeta+Enter", "ControlOrMeta+Enter"]) await page.keyboard.press(keys);
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  expect(app.runs()).toHaveLength(1);
});
