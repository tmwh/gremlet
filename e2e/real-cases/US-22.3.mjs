// US-22.3: where a harness cannot resume a moved session, the issue continues in a new session
// seeded from the transcript, and the interface marks it.
//
// The nightly runner selects one harness; this case runs the `move` scenario of e2e/real-run.mjs.
// It needs two workers and the source worker's session store: the environment names them in
// GREMLET_REAL_MOVE_TO and GREMLET_REAL_MOVE_FROM_STORE (optionally the starting worker in
// GREMLET_REAL_MOVE_FROM). The first run puts a word in the conversation and keeps running long
// enough for the case to cut the harness's own record of that session in the middle of a record;
// the team then moves, and the copy that arrives on the target is one the real harness refuses.
//
// A harness that resumes the moved session anyway has not exercised this story: that is reported
// as its own observation and is not a pass.

import { spawnSync } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));

/**
 * Whether the story happened: the second run started a new session seeded from the record, the
 * worker said why in a notice the issue shows, and the next turn answered with the word that only
 * the conversation held.
 */
export function moved(facts) {
  const findings = [];
  if (!facts.to) findings.push("the second run recorded no worker, so the move is not shown");
  else if (facts.to !== facts.target)
    findings.push(
      `the second run ran on ${facts.to}, not on the worker the team moved to (${facts.target})`,
    );
  if (facts.from && facts.from === facts.to)
    findings.push(`both runs ran on ${facts.from}, so nothing moved`);
  if (facts.placed && facts.from && facts.placed !== facts.from)
    findings.push(`the first run was expected on ${facts.placed} and ran on ${facts.from}`);
  if (!facts.damaged?.after)
    findings.push("the harness's own session record was not cut, so no refusal was set up");
  if (!facts.answered)
    findings.push(
      "the turn after the move did not answer with the word that only the conversation held",
    );

  const before = facts.sessions_before || [];
  const after = (facts.sessions_after || []).map((each) => each.id);
  const notices = facts.reseeded || [];
  const seeded = notices.length > 0;
  if (!seeded)
    return {
      verdict: "not_exercised",
      ok: false,
      findings: [
        ...findings,
        "the harness resumed the moved session natively, so the story's branch was not exercised",
      ],
    };
  if (!notices.some((each) => (each.text || "").trim()))
    findings.push("the reseed notice carries no reason from the worker");
  if (after.length <= before.length)
    findings.push("a reseed was recorded but no new session of the team appeared");
  if (!before.every((id) => after.includes(id)))
    findings.push("the moved session vanished from the issue's session view");

  return { verdict: findings.length ? "missing" : "seeded", ok: findings.length === 0, findings };
}

/** What a person reads after the case ran. */
export function announce(facts, verdict) {
  if (verdict.verdict === "not_exercised") {
    return (
      `Not exercised US-22.3 [${facts.harness}]: the issue moved from ${facts.from} to ` +
      `${facts.to} and the harness resumed the moved session there, so the story's branch was ` +
      "not exercised; the word came back in the same session."
    );
  }
  return (
    `Proved US-22.3 [${facts.harness}]: the harness refused the moved session, the issue ` +
    `continued on ${facts.to} in a new session seeded from the record, the issue shows the ` +
    `worker's reason (${JSON.stringify(facts.reseeded[0].text)}), and the next turn answered with ` +
    "the word from the conversation."
  );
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
    console.error(`Cannot prove US-22.3: ${reason}`);
    process.exit(1);
  }
  return JSON.parse(line.slice("RESULT ".length));
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const facts = prove("move");
  const verdict = moved(facts);
  if (!verdict.ok) {
    console.error(`US-22.3 [${facts.harness}] not proved: ${verdict.findings.join("; ")}`);
    if (verdict.verdict === "not_exercised") console.log(announce(facts, verdict));
    process.exit(1);
  }
  console.log(announce(facts, verdict));
}
