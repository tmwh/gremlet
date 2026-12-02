import assert from "node:assert/strict";
import { test } from "node:test";
import { accepted, listed } from "./US-15.8.mjs";

const list = (count) =>
  `${Array.from({ length: count }, (_, index) => `s${index}: test`).join("\n")}\n`;
const result = (passed, rest = "0 failed; 0 ignored; 0 measured; 0 filtered out") =>
  `test result: ok. ${passed} passed; ${rest}; finished in 9.10s\n`;

test("the count comes from the binary's own list", () => {
  assert.equal(listed(list(16)), 16);
  assert.equal(listed("s1: test\nsome_bench: bench\n"), 1);
  assert.equal(accepted({ status: 0, list: list(16), output: result(16) }), true);
  assert.equal(accepted({ status: 0, list: list(17), output: result(16) }), false);
  assert.equal(accepted({ status: 0, list: list(11), output: result(16) }), false);
});

test("a run in which tests did not execute is never accepted", () => {
  assert.equal(accepted({ status: 0, list: "", output: result(0) }), false);
  assert.equal(accepted({ status: 0, list: list(16), output: "" }), false);
  assert.equal(
    accepted({
      status: 0,
      list: list(16),
      output: result(15, "0 failed; 1 ignored; 0 measured; 0 filtered out"),
    }),
    false,
  );
  assert.equal(
    accepted({
      status: 0,
      list: list(16),
      output: result(16, "0 failed; 0 ignored; 0 measured; 2 filtered out"),
    }),
    false,
  );
  assert.equal(accepted({ status: 101, list: list(16), output: result(16) }), false);
  assert.equal(accepted({ status: null, list: list(16), output: result(16) }), false);
});
