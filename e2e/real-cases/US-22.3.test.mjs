import assert from "node:assert/strict";
import { test } from "node:test";
import { moved } from "./US-22.3.mjs";

const facts = {
  harness: "omp",
  word: "mango",
  target: "wkr_b",
  placed: "wkr_a",
  from: "wkr_a",
  to: "wkr_b",
  answered: true,
  sessions_before: ["ses_1"],
  sessions_after: [{ id: "ses_1", state: "active" }],
  reseeded: [],
};

test("a session the harness resumes on the target worker is proved natively", () => {
  const verdict = moved(facts);
  assert.equal(verdict.ok, true, verdict.findings.join("; "));
  assert.equal(verdict.verdict, "native");
});

test("a seeded session with its notice is proved as seeded", () => {
  const verdict = moved({
    ...facts,
    sessions_after: [
      { id: "ses_1", state: "archived" },
      { id: "ses_2", state: "active" },
    ],
    reseeded: [{ seq: 88, text: "the harness does not know this session" }],
  });
  assert.equal(verdict.ok, true, verdict.findings.join("; "));
  assert.equal(verdict.verdict, "seeded");
});

test("a second run on another worker than the one the team moved to is not proved", () => {
  assert.equal(moved({ ...facts, to: "wkr_c" }).ok, false);
  assert.equal(moved({ ...facts, to: null }).ok, false);
  assert.equal(moved({ ...facts, from: "wkr_b" }).ok, false);
  assert.equal(moved({ ...facts, from: "wkr_c" }).ok, false);
});

test("a turn that cannot answer from the conversation is not proved", () => {
  assert.equal(moved({ ...facts, answered: false }).ok, false);
});

test("a new session without the notice that says why is not proved", () => {
  assert.equal(
    moved({
      ...facts,
      sessions_after: [
        { id: "ses_1", state: "archived" },
        { id: "ses_2", state: "active" },
      ],
    }).ok,
    false,
  );
});

test("a reseed recorded without a new session of the team is not proved", () => {
  assert.equal(moved({ ...facts, reseeded: [{ seq: 88, text: "why" }] }).ok, false);
});

test("a session that vanished from the session view is not proved", () => {
  assert.equal(
    moved({
      ...facts,
      sessions_after: [{ id: "ses_2", state: "active" }],
      reseeded: [{ seq: 88, text: "why" }],
    }).ok,
    false,
  );
});
