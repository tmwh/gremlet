import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: ".",
  testMatch: process.env.GREMLET_COMPAT_WORKER_BIN
    ? ["**/*.spec.mjs", "**/worker-compatibility.mjs"]
    : "**/*.spec.mjs",
  workers: 1,
  retries: 0,
  forbidOnly: Boolean(process.env.CI),
  timeout: 60_000,
  expect: { timeout: 12_000 },
  use: {
    ...devices["Desktop Chrome"],
    locale: "en-US",
    serviceWorkers: "block",
  },
  reporter: [["list"], ["./reporter.mjs"]],
  outputDir: "../target/e2e/playwright",
});
