import { readFileSync } from "node:fs";
import { rustResults, writeReport } from "./report.mjs";

const [browserFile, junitFile] = process.argv.slice(2);
if (!browserFile || !junitFile) {
  console.error("Usage: node e2e/acceptance-gate.mjs <browser-results.json> <junit.xml>");
  process.exit(2);
}
const read = (file, what) => {
  try {
    return readFileSync(file, "utf8");
  } catch {
    console.error(`::error::No ${what} at ${file}.`);
    process.exit(1);
  }
};
const browser = new Map(Object.entries(JSON.parse(read(browserFile, "browser suite results"))));
const rust = rustResults(read(junitFile, "Rust test results"));
const problems = writeReport(browser, rust, { summary: true });
for (const problem of problems) console.error(`::error::${problem}`);
process.exit(problems.length ? 1 : 0);
