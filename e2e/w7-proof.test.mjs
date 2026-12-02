import assert from "node:assert/strict";
import test from "node:test";
import { validateW7Proof } from "./w7-proof.mjs";

const source = {
  revision: "a".repeat(40),
  tree: "b".repeat(40),
  runId: "42",
  attempt: "1",
};
const sample = {
  warm_ready_s: 2.5,
  incremental_checkpoint_s: 5,
  hand_over_s: 1,
  parked_restore_s: 1,
  promised_before_hand_over: 7329,
  promised_after_hand_over: 7329,
  promised_before_checkpoint: 7329,
  promised_after_checkpoint: 7329,
  promised_after_parking: 7329,
  promised_after_restore: 7329,
};
const proof = {
  ...source,
  fixture: { commit: "c".repeat(40), files: 1_000_000, packed_bytes: 10 * 1024 ** 3 },
  samples: [sample, sample, sample],
};

test("US-19.1 accepts all four exact boundaries from three same-run full-size samples", () => {
  assert.equal(validateW7Proof(proof, source), source.runId);
});

test("US-19.1 rejects absent proof and a different revision, tree, run or attempt", () => {
  for (const stale of [
    undefined,
    { ...proof, revision: "d".repeat(40) },
    { ...proof, tree: "d".repeat(40) },
    { ...proof, runId: "43" },
    { ...proof, attempt: "2" },
  ]) {
    assert.throws(() => validateW7Proof(stale, source), /not for this revision/);
  }
});

test("US-19.1 rejects a small fixture and a missing, incomplete or extra sample", () => {
  for (const fixture of [
    { ...proof.fixture, files: 64 },
    { ...proof.fixture, packed_bytes: 64 * 1024 },
  ]) {
    assert.throws(() => validateW7Proof({ ...proof, fixture }, source), /full-size fixture/);
  }
  for (const samples of [undefined, [sample], [...proof.samples, sample]]) {
    assert.throws(() => validateW7Proof({ ...proof, samples }, source), /three samples/);
  }
});

test("US-19.1 rejects each exceeded bound, missing timings, and unpreserved objects", () => {
  for (const phase of [
    "warm_ready_s",
    "incremental_checkpoint_s",
    "hand_over_s",
    "parked_restore_s",
  ]) {
    for (const value of [sample[phase] + 0.001, undefined, -1]) {
      const invalid = { ...sample, [phase]: value };
      assert.throws(
        () => validateW7Proof({ ...proof, samples: [sample, invalid, sample] }, source),
        /sample 2 must meet/,
      );
    }
  }
  const hydrated = { ...sample, promised_after_parking: sample.promised_after_parking - 1 };
  assert.throws(
    () => validateW7Proof({ ...proof, samples: [sample, hydrated, sample] }, source),
    /sample 2 did not preserve the promised objects/,
  );
});
