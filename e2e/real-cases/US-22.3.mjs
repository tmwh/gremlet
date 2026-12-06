// US-22.3: where a harness cannot resume a moved session, the issue continues in a new session
// seeded from the transcript and the interface marks it; where it can, the same session continues
// on the other worker.
//
// The nightly runner selects one harness; this case runs the `move` scenario of e2e/real-run.mjs.
// It needs a second worker: the environment names it in GREMLET_REAL_MOVE_TO, and that worker runs
// on a state directory of its own (its own harness home), which is what a session that travels
// between machines meets. The first run places the team on another online worker and states a word
// only in the conversation; one `team.update` moves the team; the second run is asked for the word,
// and the session view shows whether the session travelled or a new one was seeded from the record.

import { spawnSync } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));

/**
 * Whether the issue continued on the worker the team moved to.
 *
 * `native` is the same session continuing there; `seeded` is a new session on the target worker
 * with the notice that says why the harness could not resume, and the interface shows that notice
 * in the issue's transcript. Both are proved only with the word that lived in the conversation.
 */
export function moved(facts) {
  const findings = [];
  if (!facts.to) findings.push("the second run recorded no worker, so the move is not shown");
  else if (facts.to !== facts.target)
    findings.push(
      "the second run ran on " +
        facts.to +
        ", not on the worker the team moved to (" +
        facts.target +
        ")",
    );
  if (facts.from && facts.from === facts.to)
    findings.push(`both runs ran on ${facts.from}, so nothing moved`);
  if (facts.placed && facts.from && facts.placed !== facts.from)
    findings.push(`the first run was expected on ${facts.placed} and ran on ${facts.from}`);
  if (!facts.answered)
    findings.push(
      "the turn after the move did not answer with the word that only the conversation held",
    );

  const before = facts.sessions_before || [];
  const after = (facts.sessions_after || []).map((each) => each.id);
  const seeded = (facts.reseeded || []).length > 0 || after.length > before.length;
  if (seeded) {
    if (after.length <= before.length)
      findings.push("a reseed was recorded but no new session of the team appeared");
    if (!(facts.reseeded || []).length)
      findings.push("a new session appeared without the notice that says why it was seeded");
    const kept = before.every((id) => !after.includes(id) || after.length > before.length);
    if (!kept) findings.push("the moved session vanished from the issue's session view");
  } else if (after.length !== before.length)
    findings.push("the session view changed the sessions without a reseed notice");

  return {
    verdict: findings.length ? "missing" : seeded ? "seeded" : "native",
    ok: findings.length === 0,
    findings,
  };
}

/** What a person reads after a proved case. */
export function announce(facts, verdict) {
  const path =
    verdict.verdict === "seeded"
      ? "in a new session seeded from the record, marked in the issue: " +
        (facts.reseeded?.[0]?.text ?? "the worker's notice")
      : "in the same session, resumed by the harness on the other worker";
  return (
    "Proved US-22.3 [" +
    facts.harness +
    "]: the issue moved from " +
    facts.from +
    " to " +
    facts.to +
    " and the next turn answered with the word from the conversation, " +
    path +
    "."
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
    console.error(`US-22.3 [${facts.harness}] not proven: ${verdict.findings.join("; ")}`);
    process.exit(1);
  }
  console.log(announce(facts, verdict));
}
