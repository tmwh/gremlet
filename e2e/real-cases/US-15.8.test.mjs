import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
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

test("the wrapper records request counts from stderr without printing raw diagnostics", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "contract-output-"));
  t.after(() => rmSync(dir, { recursive: true }));
  writeFileSync(
    join(dir, "codex-contract"),
    `#!/bin/sh
if [ "$1" = "--list" ]; then
  printf '%s' '${list(3)}'
  exit
fi
[ "$1" = "--test-threads=1" ] && [ "$2" = "--nocapture" ] || exit 1
echo 'unselected diagnostic' >&2
echo 'run ended Completed: 3 model requests, 5 input, 7 cached input and 9 output tokens, cost None USD' >&2
printf '%s\\n' 'test s0 ... ok' 'test s1 ... ok' 'test s2 ... ok'
printf '%s' '${result(3)}'
`,
    { mode: 0o700 },
  );
  const run = spawnSync(
    process.execPath,
    [fileURLToPath(new URL("US-15.8.mjs", import.meta.url))],
    {
      env: {
        ...process.env,
        GREMLET_REAL_CONTRACT_DIR: dir,
        GREMLET_REAL_HARNESS: "codex",
        GREMLET_REAL_HARNESS_PATH: "/unused",
        GREMLET_REAL_MODEL: "model",
        GREMLET_REAL_ACCOUNT_HOME: dir,
      },
      encoding: "utf8",
    },
  );
  assert.equal(run.status, 0, run.stderr);
  assert.match(run.stdout, /3 model requests/);
  assert.match(run.stdout, /3 passed/);
  assert.doesNotMatch(run.stdout, /unselected diagnostic/);
});
