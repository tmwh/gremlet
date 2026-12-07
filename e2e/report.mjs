import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import { registry } from "./registry.mjs";

function unescapeXml(text) {
  return text.replace(
    /&(lt|gt|quot|apos|amp);/g,
    (_, name) => ({ lt: "<", gt: ">", quot: '"', apos: "'", amp: "&" })[name],
  );
}

/// The key a browser test reports under: the first word after `smoke/`, so a rewording of the
/// sentence after it leaves the key alone. A requirement id (`US-08.5`, `WP-38`, `ORG-1`) is
/// shared by every test that proves that story, and the report shows the story once; any other
/// key belongs to one test, and a second test claiming it is an error rather than a silent
/// overwrite of the first one's result.
export function smokeKey(title) {
  return title.split(" ", 1)[0];
}

const storyKey = /^smoke\/(?:US|WP|ORG)-/;

/**
 * Records one browser test's result under its key. A story's key keeps the worst result of the
 * tests that prove it; two tests with one key that is not a story's throw, because the report
 * would otherwise carry one of them and lose the other.
 */
export function recordResult(results, titles, title, status) {
  const key = smokeKey(title);
  const first = titles.get(key);
  if (first === undefined) {
    titles.set(key, title);
    results.set(key, status);
    return key;
  }
  if (!storyKey.test(key)) {
    throw new Error(
      `two browser tests report under the key ${key}: "${first}" and "${title}"; ` +
        "give each a key of its own in the words the report should say",
    );
  }
  if (results.get(key) === "passed" && status !== "passed") results.set(key, status);
  return key;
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
export function writeReport(browser, rust, { summary = false, w7 } = {}) {
  const problems = [];
  if (w7?.error) problems.push(`US-19.1: ${w7.error}`);
  const rows = registry.map(({ id, tag, waitsFor, rustTests, needs, proof }) => {
    let result;
    if (waitsFor.length > 0) result = `pending: ${waitsFor.join(", ")}`;
    else if (needs) result = "pending: needs a test or a feature (below)";
    else if (proof === "w7") {
      if (!w7) result = "pending: full W7 not run";
      else if (w7.error) result = "failed (full W7)";
      else result = `passed (full W7, run ${w7.runId})`;
    } else if (rustTests && !rust) result = "Rust tests, not checked here";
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
