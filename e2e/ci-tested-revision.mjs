import { execFileSync } from "node:child_process";
import { appendFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const artifactName = "tested-revision";
const sha = /^[a-f0-9]{40}$/;
const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim();

function receipt(eventName, event, repository, checkout) {
  if (!sha.test(checkout.tree)) return null;
  const pull = event.pull_request;
  if (eventName === "pull_request" && pull?.base?.ref === "master") {
    if (
      pull.head?.repo?.full_name !== repository ||
      !sha.test(pull.base.sha) ||
      !sha.test(pull.head.sha) ||
      checkout.parents.length !== 2 ||
      checkout.parents[0] !== pull.base.sha ||
      checkout.parents[1] !== pull.head.sha
    )
      return null;
    return { before: pull.base.sha, after: pull.head.sha, tree: checkout.tree };
  }
  if (
    eventName === "push" &&
    event.ref === "refs/heads/master" &&
    event.forced === false &&
    sha.test(event.before) &&
    !/^0+$/.test(event.before) &&
    sha.test(event.after) &&
    event.after === checkout.commit
  )
    return { before: event.before, after: event.after, tree: checkout.tree };
  return null;
}

function matches(expected, actual) {
  return (
    actual?.before === expected.before &&
    actual?.after === expected.after &&
    actual?.tree === expected.tree
  );
}

function checkoutInfo() {
  const commit = git("rev-parse", "HEAD");
  const headers = git("cat-file", "commit", commit).split("\n\n", 1)[0];
  const parents = Array.from(headers.matchAll(/^parent ([a-f0-9]{40})$/gm), ([, parent]) => parent);
  return { commit, parents, tree: git("rev-parse", "HEAD^{tree}") };
}

const gh = (path, args = []) =>
  execFileSync("gh", ["api", path, ...args], {
    timeout: 10_000,
    maxBuffer: 2 * 1024 * 1024,
    stdio: ["ignore", "pipe", "ignore"],
  });

function priorSuccess(repository, workflow, expected) {
  const actions = `repos/${repository}/actions`;
  const query = new URLSearchParams({
    event: "pull_request",
    head_sha: expected.after,
    status: "success",
    per_page: "10",
  });
  const { workflow_runs: runs } = JSON.parse(gh(`${actions}/workflows/${workflow}/runs?${query}`));
  for (const run of runs) {
    if (
      run.event !== "pull_request" ||
      run.status !== "completed" ||
      run.conclusion !== "success" ||
      run.head_sha !== expected.after ||
      run.head_repository?.full_name !== repository ||
      !Number.isSafeInteger(run.id) ||
      !Number.isSafeInteger(run.run_attempt)
    )
      continue;

    const name = `${artifactName}-${run.run_attempt}`;
    const { artifacts } = JSON.parse(gh(`${actions}/runs/${run.id}/artifacts?name=${name}`));
    const artifact = artifacts.find(
      (a) =>
        a.name === name &&
        a.expired === false &&
        a.size_in_bytes <= 4096 &&
        Number.isSafeInteger(a.id),
    );
    if (!artifact) continue;
    const scratch = mkdtempSync(join(tmpdir(), "tested-revision-"));
    try {
      const zip = join(scratch, "receipt.zip");
      writeFileSync(zip, gh(`${actions}/artifacts/${artifact.id}/zip`));
      const actual = JSON.parse(
        execFileSync("unzip", ["-p", zip, "tested-revision.json"], {
          timeout: 5_000,
          maxBuffer: 4096,
          stdio: ["ignore", "pipe", "ignore"],
        }),
      );
      if (matches(expected, actual)) return run.id;
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
  }
  return null;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { GITHUB_EVENT_NAME, GITHUB_EVENT_PATH, GITHUB_REPOSITORY, GITHUB_OUTPUT, RUNNER_TEMP } =
    process.env;
  const [workflow] = process.argv.slice(2);
  try {
    const event = JSON.parse(readFileSync(GITHUB_EVENT_PATH, "utf8"));
    const expected = receipt(GITHUB_EVENT_NAME, event, GITHUB_REPOSITORY, checkoutInfo());
    if (expected && GITHUB_EVENT_NAME === "pull_request") {
      writeFileSync(join(RUNNER_TEMP, "tested-revision.json"), JSON.stringify(expected));
      appendFileSync(GITHUB_OUTPUT, "recorded=true\n");
    } else if (expected && GITHUB_EVENT_NAME === "push") {
      const run = priorSuccess(GITHUB_REPOSITORY, workflow, expected);
      if (run) {
        console.log(
          `Reusing successful pull-request workflow run ${run} for the same range and tested tree.`,
        );
        appendFileSync(GITHUB_OUTPUT, "reuse=true\n");
      }
    }
  } catch {
    console.log("No usable prior result; run the checks normally.");
  }
}

export { matches, receipt };
