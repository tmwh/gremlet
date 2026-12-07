import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";
import { recordResult, smokeKey } from "./report.mjs";

const record = (entries) => {
  const results = new Map();
  const titles = new Map();
  for (const [title, status] of entries) recordResult(results, titles, title, status);
  return results;
};

test("a smoke key is the first word after smoke/, so the sentence may be reworded", () => {
  assert.equal(
    smokeKey("smoke/provider-logins lists every provider login"),
    "smoke/provider-logins",
  );
  assert.equal(smokeKey("smoke/settings-fit keeps Settings in view"), "smoke/settings-fit");
});

test("two tests claiming one key that is not a story's are an error, not a silent overwrite", () => {
  assert.throws(
    () =>
      record([
        ["smoke/provider-logins lists every provider login", "passed"],
        ["smoke/provider-logins starts the run that waited", "passed"],
      ]),
    /two browser tests report under the key smoke\/provider-logins: "smoke\/provider-logins lists every provider login" and "smoke\/provider-logins starts the run that waited"/,
  );
});

test("a story's key is shared by every test that proves it, and a failure anywhere fails it", () => {
  const results = record([
    ["smoke/US-21.2 every screen fits a phone at 390 wide", "passed"],
    ["smoke/US-21.2 the issue list keeps its columns", "failed"],
    ["smoke/US-21.2 the inbox fits a phone too", "passed"],
  ]);
  assert.deepEqual([...results], [["smoke/US-21.2", "failed"]]);
});

test("the renamed smokes each report under a key of their own", () => {
  const titles = [
    "smoke/provider-logins lists every oh-my-pi provider login of a worker, chooses one, and starts the run that waited for it",
    "smoke/intake-routing sets a project's intake team and ordered routing rules, and an issue says how it was assigned",
    "smoke/on-demand-hiring a team hired on demand by the managing team's lead shows who hired it and for which issue",
    "smoke/team-first-run a new organization pairs a computer, adds a project and a team in the browser, and the team's first issue runs to the end",
    "smoke/reporting-tree shows a project's teams as a tree under the member they report to, and changes a reporting line and archives a team from it",
    "smoke/settings-fit keeps Settings in view at 1280x720 while a long list of projects and teams scrolls",
    "smoke/hiring-policy sets the hiring policy, narrows it on a managing team, and hires from its range while its team of that kind is busy, which no worker can run",
    "smoke/template-versions saves a team as a template, publishes a team under it, and archives the template and brings it back",
    "smoke/personal-workers pairs this computer from the browser's Add worker dialog and from the link the CLI prints, as named personal workers",
  ];
  const results = record(titles.map((title) => [title, "passed"]));
  assert.deepEqual(
    [...results.keys()],
    [
      "smoke/provider-logins",
      "smoke/intake-routing",
      "smoke/on-demand-hiring",
      "smoke/team-first-run",
      "smoke/reporting-tree",
      "smoke/settings-fit",
      "smoke/hiring-policy",
      "smoke/template-versions",
      "smoke/personal-workers",
    ],
  );
});

test("no two smokes in the suite claim one key unless the key is a story's", () => {
  const directory = new URL(".", import.meta.url);
  const claimed = new Map();
  for (const file of readdirSync(directory).filter((name) => name.endsWith(".spec.mjs"))) {
    // Every title literal that starts a smoke key, however it is passed: `test(` and the
    // wrapper the pushed specs use put the title on the line after the call.
    for (const [, title] of readFileSync(new URL(file, directory), "utf8").matchAll(
      /"(smoke\/[^"]*)"/g,
    )) {
      const key = smokeKey(title);
      const first = claimed.get(key);
      if (first === undefined) {
        claimed.set(key, { file, title });
        continue;
      }
      if (/^smoke\/(?:US|WP|ORG)-/.test(key)) continue;
      assert.fail(
        `${file} and ${first.file} both report under ${key}: "${title}" and "${first.title}"`,
      );
    }
  }
});
