import assert from "node:assert/strict";
import { test } from "node:test";
import { lostWorker, moved } from "./US-22.3.mjs";

const facts = {
  harness: "codex",
  word: "mango",
  target: "wkr_b",
  placed: "wkr_a",
  from: "wkr_a",
  to: "wkr_b",
  target_start_seq: 72,
  damaged: { path: "/store/rollout.jsonl", ref: "thr_1", before: 900, after: 540 },
  answered: true,
  runs: [{ id: "run_1" }, { id: "run_2" }],
  source_session: { platform_id: "ses_1", native_id: "native_1", manifest_version: 0 },
  target_session: {
    platform_id: "ses_1",
    native_id: "native_2",
    manifest_version: 1,
    manifest_writer: "wkr_b",
    manifest_run: "run_2",
  },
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
    target_session: { ...facts.target_session, native_id: facts.source_session.native_id },
    reseeded: [],
  });
  assert.equal(verdict.ok, false);
  assert.equal(verdict.verdict, "not_exercised");
  assert.match(verdict.findings.at(-1), /not exercised/);
});

test("a target that did not answer is not a native resume", () => {
  const verdict = moved({
    ...facts,
    answered: false,
    target_session: { ...facts.target_session, native_id: facts.source_session.native_id },
    reseeded: [],
  });
  assert.equal(verdict.verdict, "missing");
  assert.match(verdict.findings.at(-1), /no reseed/);
});

test("a seeded session without the worker's reason is not proved", () => {
  assert.equal(moved({ ...facts, reseeded: [{ seq: 88, text: "  " }] }).ok, false);
});

test("a notice before the target run's divider does not mark its session", () => {
  assert.equal(moved({ ...facts, target_start_seq: 90 }).ok, false);
});

test("a reseed must change the native session, not the platform session", () => {
  for (const changes of [{ native_id: "native_1" }, { platform_id: "ses_2" }])
    assert.equal(
      moved({ ...facts, target_session: { ...facts.target_session, ...changes } }).ok,
      false,
    );
});

test("the target run must persist the next manifest itself", () => {
  for (const changes of [
    { manifest_version: 0 },
    { manifest_writer: "wkr_a" },
    { manifest_run: "run_1" },
  ])
    assert.equal(
      moved({ ...facts, target_session: { ...facts.target_session, ...changes } }).ok,
      false,
    );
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

const lost = {
  ...facts,
  lost_native_id: "native_1",
  source_session: { ...facts.source_session, native_id: null },
  recovery: { outcome: "forced" },
  usage: [{ run: "run_1" }, { run: "run_2" }],
  reseeded: [
    { seq: 88, text: "the platform has no harness session to resume: the worker went away" },
  ],
};

test("a lost worker can prove a seeded start without pretending the harness refused", () => {
  const verdict = lostWorker(lost);
  assert.equal(verdict.ok, true, verdict.findings.join("; "));
  assert.equal(lostWorker({ ...lost, reseeded: facts.reseeded }).ok, false);
  assert.equal(lostWorker({ ...lost, target_start_seq: 90 }).ok, false);
});

test("worker-loss proof requires unsynced source, real usage, a new native id, and the answer", () => {
  for (const changes of [
    { source_session: { ...lost.source_session, manifest_version: 1 } },
    { source_session: facts.source_session },
    { lost_native_id: null },
    { lost_native_id: lost.target_session.native_id },
    { recovery: { outcome: "finished" } },
    { usage: [{ run: "run_2" }] },
    { answered: false },
  ])
    assert.equal(lostWorker({ ...lost, ...changes }).ok, false);
});
