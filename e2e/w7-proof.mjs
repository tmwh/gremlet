import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const sha = /^[a-f0-9]{40}$/;
const decimal = /^[1-9]\d*$/;
const limits = {
  warm_ready_s: 2.5,
  incremental_checkpoint_s: 5,
  hand_over_s: 1,
  parked_restore_s: 1,
};
const promiseCounts = [
  "promised_before_hand_over",
  "promised_after_hand_over",
  "promised_before_checkpoint",
  "promised_after_checkpoint",
  "promised_after_parking",
  "promised_after_restore",
];
const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim();

export function w7Source(revision) {
  return {
    revision,
    tree: git("rev-parse", "HEAD^{tree}"),
    runId: process.env.GITHUB_RUN_ID,
    attempt: process.env.GITHUB_RUN_ATTEMPT,
  };
}

export function validateW7Proof(proof, source) {
  if (
    !sha.test(source.revision ?? "") ||
    !sha.test(source.tree ?? "") ||
    !decimal.test(source.runId ?? "") ||
    !decimal.test(source.attempt ?? "") ||
    Object.entries(source).some(([key, value]) => proof?.[key] !== value)
  ) {
    throw new Error("W7 proof is not for this revision, tree, workflow run and attempt");
  }
  const { fixture, samples } = proof;
  if (
    !sha.test(fixture?.commit ?? "") ||
    !Number.isSafeInteger(fixture.files) ||
    fixture.files < 1_000_000 ||
    !Number.isSafeInteger(fixture.packed_bytes) ||
    fixture.packed_bytes < 10 * 1024 ** 3
  ) {
    throw new Error("W7 proof does not describe the full-size fixture");
  }
  if (!Array.isArray(samples) || samples.length !== 3) {
    throw new Error("W7 proof must have three samples");
  }
  for (const [index, sample] of samples.entries()) {
    for (const [phase, limit] of Object.entries(limits)) {
      const value = sample?.[phase];
      if (!Number.isFinite(value) || value < 0 || value > limit) {
        throw new Error(`W7 sample ${index + 1} must meet the ${phase} bound of ${limit} s`);
      }
    }
    const promised = sample.promised_before_hand_over;
    if (
      !Number.isSafeInteger(promised) ||
      promised < 1 ||
      promiseCounts.some((field) => sample[field] !== promised)
    ) {
      throw new Error(`W7 sample ${index + 1} did not preserve the promised objects`);
    }
  }
  return source.runId;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [fixtureFile, samplesFile] = process.argv.slice(2);
  const source = w7Source(git("rev-parse", "HEAD"));
  const proof = {
    ...source,
    fixture: JSON.parse(readFileSync(fixtureFile, "utf8")),
    samples: JSON.parse(readFileSync(samplesFile, "utf8")),
  };
  validateW7Proof(proof, source);
  console.log(JSON.stringify(proof));
}
