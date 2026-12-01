import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import { registry } from "./registry.mjs";

function unescapeXml(text) {
  return text.replace(
    /&(lt|gt|quot|apos|amp);/g,
    (_, name) => ({ lt: "<", gt: ">", quot: '"', apos: "'", amp: "&" })[name],
  );
}

/** Every test case in a nextest JUnit report, as `<binary id> <test name>` mapped to passed or failed. */
export function rustResults(junit) {
  const results = new Map();
  for (const [, attributes, body = ""] of junit.matchAll(
    /<testcase\b([^>]*?)(?:\/>|>([\s\S]*?)<\/testcase>)/g,
  )) {
    const attribute = (name) =>
      unescapeXml(attributes.match(new RegExp(`\\b${name}="([^"]*)"`))?.[1] ?? "");
    const failed = /<(failure|error|skipped)\b/.test(body);
    results.set(`${attribute("classname")} ${attribute("name")}`, failed ? "failed" : "passed");
  }
  return results;
}

/**
 * Writes the acceptance report from the browser suite's results and, when given, the Rust tests'
 * results of the same CI run. Returns the problems that fail the acceptance job: a case proved by
 * Rust tests whose named test did not run or did not pass.
 */
export function writeReport(browser, rust, { summary = false } = {}) {
  const problems = [];
  const rows = registry.map(({ id, tag, waitsFor, rustTests, needs }) => {
    let result;
    if (waitsFor.length > 0) result = `pending: ${waitsFor.join(", ")}`;
    else if (needs) result = "pending: needs a test or a feature (below)";
    else if (rustTests && !rust) result = "Rust tests, not checked here";
    else if (rustTests) {
      const missing = rustTests.filter((test) => !rust.has(test));
      const failed = rustTests.filter((test) => rust.get(test) === "failed");
      for (const test of missing) problems.push(`${id}: ${test} did not run`);
      for (const test of failed) problems.push(`${id}: ${test} did not pass`);
      result = missing.length || failed.length ? "failed (Rust tests)" : "passed (Rust tests)";
    } else result = browser.get(id) ?? (tag === "stub" ? "not run" : "outside stub suite");
    return `| ${id} | ${tag} | ${result} |`;
  });
  const smoke = [...browser]
    .filter(([id]) => id.startsWith("smoke/"))
    .map(([id, result]) => `| ${id} | smoke | ${result} |`);
  const report = [
    "## M1 acceptance — stub suite",
    "",
    "| Acceptance ID | Tag | Result |",
    "| --- | --- | --- |",
    ...rows,
    ...smoke,
    "",
    "### Waiting for a test or a feature, not a package",
    "",
    ...registry.filter(({ needs }) => needs).map(({ id, needs }) => `- ${id}: needs ${needs}`),
    "",
    ...problems.map((problem) => `- ${problem}`),
    "",
  ].join("\n");
  const directory = new URL("../target/e2e/", import.meta.url);
  mkdirSync(directory, { recursive: true });
  writeFileSync(new URL("acceptance.md", directory), report);
  if (summary && process.env.GITHUB_STEP_SUMMARY)
    appendFileSync(process.env.GITHUB_STEP_SUMMARY, report);
  return problems;
}
