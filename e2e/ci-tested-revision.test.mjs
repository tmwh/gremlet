import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { matches, receipt } from "./ci-tested-revision.mjs";

const repository = "example/project";
const before = "a".repeat(40);
const after = "b".repeat(40);
const tree = "c".repeat(40);
const merge = "d".repeat(40);
const unrelated = "e".repeat(40);
const pull = {
  pull_request: {
    base: { ref: "master", sha: before },
    head: { sha: after, repo: { full_name: repository } },
  },
};
const push = { before, after, forced: false, ref: "refs/heads/master" };
const pullCheckout = { commit: merge, parents: [before, after], tree };
const pushCheckout = { commit: after, parents: [before], tree };

test("reuses a fast-forward of the range and tree tested by the PR", () => {
  const tested = receipt("pull_request", pull, repository, pullCheckout);
  const pushed = receipt("push", push, repository, pushCheckout);
  assert.deepEqual(tested, { before, after, tree });
  assert.equal(matches(pushed, tested), true);
});

test("does not reuse when the range, checkout, or tree differs", () => {
  const tested = receipt("pull_request", pull, repository, pullCheckout);
  assert.equal(
    matches(receipt("push", { ...push, before: unrelated }, repository, pushCheckout), tested),
    false,
  );
  assert.equal(
    matches(receipt("push", push, repository, { ...pushCheckout, tree: unrelated }), tested),
    false,
  );
  assert.equal(receipt("push", push, repository, { ...pushCheckout, commit: unrelated }), null);
  assert.equal(
    receipt("pull_request", pull, repository, { ...pullCheckout, parents: [unrelated, after] }),
    null,
  );
  assert.equal(matches({ before, after, tree }, null), false);
});

test("does not record results for a fork or reuse them on a force push or tag", () => {
  assert.equal(receipt("pull_request", pull, "example/another", pullCheckout), null);
  assert.equal(receipt("push", { ...push, forced: true }, repository, pushCheckout), null);
  assert.equal(
    receipt("push", { ...push, ref: "refs/tags/v0.0.1" }, repository, pushCheckout),
    null,
  );
});

test("only a successful workflow's matching artifact suppresses the checks", () => {
  const scratch = mkdtempSync(join(tmpdir(), "ci-revision-test-"));
  try {
    const git = (...args) => execFileSync("git", args, { cwd: scratch, encoding: "utf8" }).trim();
    git("init", "--quiet", "--initial-branch=master");
    execFileSync("git", ["fast-import", "--quiet"], {
      cwd: scratch,
      input:
        "commit refs/heads/master\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 4\ntest\nM 100644 inline fixture\ndata 4\ntest\n\ndone\n",
    });
    const revision = {
      before,
      after: git("rev-parse", "HEAD"),
      tree: git("rev-parse", "HEAD^{tree}"),
    };
    const executable = fileURLToPath(new URL("./ci-tested-revision.mjs", import.meta.url));
    const fakeBin = join(scratch, "bin");
    const output = join(scratch, "output");
    const event = join(scratch, "push.json");
    const archive = join(scratch, "receipt.zip");
    const artifact = join(scratch, "tested-revision.json");
    mkdirSync(fakeBin);
    writeFileSync(
      join(fakeBin, "gh"),
      '#!/bin/sh\ncase "$2" in\n  */workflows/ci.yml/runs*) printf "%s" "$MOCK_RUNS";;\n  */runs/17/artifacts*) printf "%s" "$MOCK_ARTIFACTS";;\n  */artifacts/42/zip) cat "$MOCK_ARCHIVE";;\n  *) exit 1;;\nesac\n',
      { mode: 0o700 },
    );
    writeFileSync(event, JSON.stringify({ ...push, after: revision.after }));
    const run = {
      id: 17,
      run_attempt: 1,
      head_sha: revision.after,
      head_repository: { full_name: repository },
      event: "pull_request",
      status: "completed",
      conclusion: "success",
    };
    const check = (actual, workflowRun) => {
      writeFileSync(artifact, JSON.stringify(actual));
      writeFileSync(output, "");
      rmSync(archive, { force: true });
      execFileSync("zip", ["-q", archive, "tested-revision.json"], { cwd: scratch });
      execFileSync(process.execPath, [executable, "ci.yml"], {
        cwd: scratch,
        env: {
          ...process.env,
          PATH: `${fakeBin}:${process.env.PATH}`,
          GITHUB_REPOSITORY: repository,
          GITHUB_EVENT_NAME: "push",
          GITHUB_EVENT_PATH: event,
          GITHUB_OUTPUT: output,
          MOCK_RUNS: JSON.stringify({ workflow_runs: [workflowRun] }),
          MOCK_ARTIFACTS: JSON.stringify({
            artifacts: [{ name: "tested-revision-1", id: 42, expired: false, size_in_bytes: 300 }],
          }),
          MOCK_ARCHIVE: archive,
        },
      });
      return readFileSync(output, "utf8");
    };
    assert.equal(check(revision, run), "reuse=true\n");
    assert.equal(check({ ...revision, tree: unrelated }, run), "");
    assert.equal(check(revision, { ...run, conclusion: "failure" }), "");
    assert.equal(check(revision, { ...run, run_attempt: 2 }), "");
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});
