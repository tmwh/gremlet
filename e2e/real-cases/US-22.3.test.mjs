import assert from "node:assert/strict";
import { test } from "node:test";
import { moved } from "./US-22.3.mjs";

const facts = {
  harness: "codex",
  word: "mango",
  target: "wkr_b",
  placed: "wkr_a",
  from: "wkr_a",
  to: "wkr_b",
  damaged: { path: "/store/rollout.jsonl", ref: "thr_1", before: 900, after: 540 },
  answered: true,
  sessions_before: ["ses_1"],
  sessions_after: [
    { id: "ses_1", state: "archived" },
    { id: "ses_2", state: "active" },
  ],
  reseeded: [{ seq: 88, text: "the harness refused the session: rollout is corrupt" }],
};

test("a refused copy, a seeded session with its reason and the word is the story", () => {
  const verdict = moved(facts);
  assert.equal(verdict.ok, true, verdict.findings.join("; "));
  assert.equal(verdict.verdict, "seeded");
});

test("a native resume is its own observation and never a pass", () => {
  const verdict = moved({
    ...facts,
    sessions_after: [{ id: "ses_1", state: "active" }],
    reseeded: [],
  });
  assert.equal(verdict.ok, false);
  assert.equal(verdict.verdict, "not_exercised");
  assert.match(verdict.findings.at(-1), /not exercised/);
});

test("a seeded session without the worker's reason is not proved", () => {
  assert.equal(moved({ ...facts, reseeded: [{ seq: 88, text: "  " }] }).ok, false);
});

test("a reseed recorded without a new session of the team is not proved", () => {
  assert.equal(moved({ ...facts, sessions_after: [{ id: "ses_1", state: "archived" }] }).ok, false);
});

test("a new session that lost the moved one is not proved", () => {
  assert.equal(moved({ ...facts, sessions_after: [{ id: "ses_2", state: "active" }] }).ok, false);
});

test("a second run on another worker than the one the team moved to is not proved", () => {
  assert.equal(moved({ ...facts, to: "wkr_c" }).ok, false);
  assert.equal(moved({ ...facts, to: null }).ok, false);
  assert.equal(moved({ ...facts, from: "wkr_b" }).ok, false);
});

test("an undamaged record and a turn that cannot answer are not proved", () => {
  assert.equal(moved({ ...facts, damaged: null }).ok, false);
  assert.equal(moved({ ...facts, damaged: { after: 0 } }).ok, false);
  assert.equal(moved({ ...facts, answered: false }).ok, false);
});
