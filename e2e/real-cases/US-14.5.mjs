// US-14.5: a steer sent mid-run changes the actual same-turn outcome, not just the receipt.
//
// The nightly runner selects one harness; this case runs the `steer` scenario of e2e/real-run.mjs:
// the issue asks for a file holding one word, and once the run is under way a steer replaces that
// word. It exits zero only when the steer was accepted, no second run was started for it, the file
// in the workspace holds the steered word, and the write came after the steer.

import { spawnSync } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));

/** The directive lines of a file, trimmed and lowercased, ignoring blank ones. */
export function lines(file) {
  return (file || "")
    .split("\n")
    .map((line) => line.trim().toLowerCase())
    .filter(Boolean);
}

/**
 * Whether the steer changed this turn's work: it was accepted in the run that was going, the file
 * the run was asked for now holds the steered word and not the one it replaced, and the last write
 * to it came after the steer.
 */
export function steerMoved({ runs, receipt, steer_seq, last_write_seq, file }) {
  const findings = [];
  if (runs !== 1)
    findings.push("the steer produced " + runs + " runs; it must stay in the running one");
  if (receipt !== "accepted") findings.push("the steer's receipt is " + (receipt ?? "missing"));
  if (steer_seq === null || steer_seq === undefined) findings.push("no steer.accepted event");
  const held = lines(file);
  if (!file) findings.push("report.txt is not in the workspace");
  else if (!held.includes("omega")) findings.push("report.txt does not hold the steered word");
  else if (held.includes("alpha"))
    findings.push("report.txt still holds the word the steer replaced");
  if (
    steer_seq !== null &&
    steer_seq !== undefined &&
    (!last_write_seq || last_write_seq < steer_seq)
  ) {
    findings.push(
      "report.txt was last written before the steer, so this turn's work did not change",
    );
  }
  return { ok: findings.length === 0, findings };
}

function prove(scenario) {
  const result = spawnSync(process.execPath, ["e2e/real-run.mjs", "prove", scenario], {
    cwd: root,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    env: { GREMLET_REAL_WAIT_MS: "300000", ...process.env },
    timeout: 840_000,
    killSignal: "SIGKILL",
  });
  const line = (result.stdout || "").split("\n").find((each) => each.startsWith("RESULT "));
  if (result.status !== 0 || !line) {
    const reason =
      (result.stderr || "")
        .split("\n")
        .filter((each) => each.startsWith("FAIL "))
        .at(-1)
        ?.replace("FAIL ", "") ||
      (result.error ? result.error.message : "the run produced no result");
    console.error("Cannot prove US-14.5: " + reason);
    process.exit(1);
  }
  return JSON.parse(line.slice("RESULT ".length));
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const facts = prove("steer");
  const verdict = steerMoved(facts);
  if (!verdict.ok) {
    console.error("US-14.5 [" + facts.harness + "] not proven: " + verdict.findings.join("; "));
    process.exit(1);
  }
  console.log("Proved US-14.5 [" + facts.harness + "]: the steer changed this turn's file.");
}
