import { readFileSync } from "node:fs";
import { rustResults, writeReport } from "./report.mjs";
import { validateW7Proof, w7Source } from "./w7-proof.mjs";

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
let w7;
if (process.env.W7_REQUIRED === "true") {
  try {
    if (process.env.W7_RESULT !== "success" || !process.env.W7_PROOF) {
      throw new Error("the full-size W7 job did not succeed and provide proof");
    }
    w7 = {
      runId: validateW7Proof(JSON.parse(process.env.W7_PROOF), w7Source(process.env.W7_REVISION)),
    };
  } catch (error) {
    w7 = { error: error.message };
  }
}
const problems = writeReport(browser, rust, { summary: true, w7 });
for (const problem of problems) console.error(`::error::${problem}`);
process.exit(problems.length ? 1 : 0);
