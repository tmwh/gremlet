import assert from "node:assert/strict";
import { test } from "node:test";
import { buildProblems } from "./real-install.mjs";

const sha = "a".repeat(40);
const builds = ["server", "source worker", "target worker"].map((label) => ({
  label,
  commit: sha,
}));

test("every build must report the exact checkout commit", () => {
  assert.deepEqual(buildProblems(sha, builds), []);
  for (const index of builds.keys()) {
    for (const commit of ["b".repeat(40), sha.slice(0, 12), null]) {
      const candidates = builds.map((build, i) => (i === index ? { ...build, commit } : build));
      assert.deepEqual(buildProblems(sha, candidates), [
        `${builds[index].label}: ${commit ?? "unavailable"} (expected ${sha})`,
      ]);
    }
  }
  assert.equal(buildProblems(undefined, builds).length, builds.length);
});
