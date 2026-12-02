import assert from "node:assert/strict";
import { test } from "node:test";
import { lines, steerMoved } from "./US-14.5.mjs";

const moved = {
  runs: 1,
  receipt: "accepted",
  steer_seq: 7,
  last_write_seq: 12,
  file: "omega\n",
};

test("an accepted steer whose write comes after it and changes the file is proven", () => {
  assert.equal(steerMoved(moved).ok, true);
});

test("a second run for the steer is not a same-turn outcome", () => {
  assert.equal(steerMoved({ ...moved, runs: 2 }).ok, false);
});

test("a receipt alone proves nothing", () => {
  assert.equal(steerMoved({ ...moved, receipt: "pending" }).ok, false);
  assert.equal(steerMoved({ ...moved, receipt: null }).ok, false);
});

test("the file must hold the steered word and not the one it replaced", () => {
  assert.equal(steerMoved({ ...moved, file: "alpha\n" }).ok, false);
  assert.equal(steerMoved({ ...moved, file: "omega\nalpha\n" }).ok, false);
  assert.equal(steerMoved({ ...moved, file: null }).ok, false);
});

test("a write that came before the steer did not change this turn", () => {
  assert.equal(steerMoved({ ...moved, last_write_seq: 6 }).ok, false);
  assert.equal(steerMoved({ ...moved, last_write_seq: null }).ok, false);
  assert.equal(steerMoved({ ...moved, steer_seq: null }).ok, false);
});

test("the file is read by line, so surrounding text does not decide it", () => {
  assert.deepEqual(lines("  Omega \n\n finished.\n"), ["omega", "finished."]);
});
