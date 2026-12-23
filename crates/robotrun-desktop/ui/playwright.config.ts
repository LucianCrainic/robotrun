import { defineConfig } from "@playwright/test";

// `pnpm test`: the built UI (`pnpm build`) in the installed Chrome, served by
// a debug build of robotrun-web. See tests/app.ts.
export default defineConfig({
  testDir: "tests",
  outputDir: "../../../target/ui-tests",
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  reporter: "list",
  timeout: 45_000,
  expect: { timeout: 10_000 },
  use: { channel: "chrome", viewport: { width: 1440, height: 900 }, screenshot: "only-on-failure" },
});
