import assert from "node:assert/strict";
import { test } from "node:test";
import { compaction } from "./US-20.7.mjs";

const reported = {
  harness: "claude",
  compactions: 1,
  compactions_seen: [{ seq: 40, trigger: "auto", tokens_before: 31_000, tokens_after: 1_200 }],
  restored: [{ seq: 41, outcome: "redelivered", via: "hook" }],
  answered: true,
};

test("a reported compaction whose context was restored and answered is proven", () => {
  assert.deepEqual(compaction(reported).verdict, "proven");
  assert.equal(compaction(reported).ok, true);
});

test("a reported compaction without the standing context's fate is not proven", () => {
  assert.equal(compaction({ ...reported, restored: [] }).ok, false);
  assert.equal(compaction({ ...reported, restored: [{ seq: 41, outcome: null }] }).ok, false);
});

test("a compaction the next turn cannot answer from is not proven", () => {
  assert.equal(compaction({ ...reported, answered: false }).ok, false);
});

test("a harness that did not compact where the spike recorded one is not proven", () => {
  const silent = {
    ...reported,
    compactions: 0,
    compactions_seen: [],
    restored: [],
    answered: false,
  };
  assert.equal(compaction({ ...silent, harness: "omp" }).ok, false);
  assert.equal(compaction({ ...silent, harness: "claude" }).ok, false);
});

test("a recorded absence is reported as absent, never as proof", () => {
  const silent = {
    ...reported,
    compactions: 0,
    compactions_seen: [],
    restored: [],
    answered: false,
  };
  const verdict = compaction({ ...silent, harness: "codex" });
  assert.equal(verdict.ok, true);
  assert.equal(verdict.verdict, "absent");
  assert.equal(compaction({ ...reported, harness: "codex" }).verdict, "proven");
});
