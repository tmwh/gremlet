import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: ".",
  testMatch: "**/*.spec.mjs",
  grepInvert:
    process.env.CI || process.env.GREMLET_COMPAT_WORKER_BIN || process.env.GREMLET_COMPAT_STUB_BIN
      ? undefined
      : /\bUS-28\.2\b/,
  workers: 1,
  retries: 0,
  forbidOnly: Boolean(process.env.CI),
  timeout: 60_000,
  expect: { timeout: 12_000 },
  use: {
    ...devices["Desktop Chrome"],
    locale: "en-US",
    serviceWorkers: "block",
    trace: "retain-on-failure",
  },
  reporter: [["list"], ["./reporter.mjs"]],
  outputDir: "../target/e2e/playwright",
});
