import assert from "node:assert/strict";
import { test } from "node:test";
import { floor } from "./US-15.7.mjs";

const sha = "76c6d86a4400930600a59651a89da85ac5f9e00b65f0f46e7404e1df5d72a772";
const done = {
  worktree: true,
  shell: "gremlet-shell\n",
  notes: "Notes\nedited\n",
  image: { png: true, width: 4, height: 4, sha256: sha },
  image_expected_sha256: sha,
  fetch: "Example Domain\n",
  subagent: "delegated\n",
  tool_calls: 9,
};

test("one proof of each capability in the workspace is proven", () => {
  assert.equal(floor(done).ok, true, floor(done).findings.join("; "));
});

test("the image must be the image the workspace held, at its size", () => {
  assert.equal(floor({ ...done, image: { ...done.image, width: 8 } }).ok, false);
  assert.equal(floor({ ...done, image: { ...done.image, sha256: "0".repeat(64) } }).ok, false);
  assert.equal(floor({ ...done, image: { ...done.image, png: false } }).ok, false);
  assert.equal(floor({ ...done, image: null }).ok, false);
});

test("each capability is checked on its own file", () => {
  assert.equal(floor({ ...done, worktree: false }).ok, false);
  assert.equal(floor({ ...done, shell: "uname\n" }).ok, false);
  assert.equal(floor({ ...done, notes: "Notes\n" }).ok, false);
  assert.equal(floor({ ...done, fetch: null }).ok, false);
  assert.equal(floor({ ...done, fetch: "https://example.com/" }).ok, false);
  assert.equal(floor({ ...done, subagent: "hand\n" }).ok, false);
  assert.equal(floor({ ...done, tool_calls: 0 }).ok, false);
});
