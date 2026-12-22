import { expect, runAll, test } from "./app";

test("a failure seen before Robot crashed stays on screen", async ({ app, page }) => {
  app.reports({ First: "PASS", Second: "FAIL" });
  await runAll(page);
  const failures = page.locator(".panel", { has: page.locator(".title", { hasText: "Failures" }) });
  await expect(failures).toContainText("Second");
  app.crash(137);
  await expect(page.getByText("Execution error").first()).toBeVisible();
  await expect(page.getByText("exit 137").first()).toBeVisible();
  await expect(failures).toContainText("Second");
  await expect(failures.locator(".count")).toHaveText("1");
});

test("a run that never tested anything is not reported as passed", async ({ app, page }) => {
  await runAll(page);
  app.crash(252);
  await expect(page.getByText("Execution error").first()).toBeVisible();
  await expect(page.getByText("No failures reported")).toBeVisible();
  await expect(page.getByText("Every finished test passed")).toBeHidden();
});
