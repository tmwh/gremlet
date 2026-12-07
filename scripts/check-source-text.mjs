#!/usr/bin/env node
// Source rule: the repository carries no tracker issue codes. A comment, a test name or a
// paragraph says what it covers in its own words, and keeps a requirement id (US-08.5, WP-30,
// D67, ORG-9), a specification section, or a threat-model finding (H3, M3). A work item's code
// names one row of a tracker, and this repository is not that tracker. Run it with
// `just source-text`; it reads every tracked text file.

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

// Assembled from pieces so that this file passes its own rule.
const families = ["TM" + "W", "GR" + "EM", "SC" + "R"];
const code = new RegExp(`\\b(?:${families.join("|")})-\\d+`);

const files = execFileSync("git", ["ls-files", "-z"], { encoding: "utf8" })
  .split("\0")
  .filter(Boolean);
const problems = [];
for (const file of files) {
  let text;
  try {
    text = readFileSync(file, "utf8");
  } catch {
    continue;
  }
  if (text.includes("\0")) continue;
  text.split("\n").forEach((line, index) => {
    for (const match of line.matchAll(new RegExp(code, "g"))) {
      problems.push(
        `${file}:${index + 1}: names a tracker issue code (${match[0]}); say what it covers in its own words`,
      );
    }
  });
}

if (problems.length > 0) {
  console.error(problems.join("\n"));
  process.exit(1);
}
