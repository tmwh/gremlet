// US-22.3: where a harness cannot resume a moved session, the issue continues in a new session
// seeded from the transcript, and the interface marks it.
//
// The nightly runner selects one harness; this case runs the `move` scenario of e2e/real-run.mjs.
// It needs two workers and the source worker's session store (for a harness whose journal is cut).
// The first run puts a word in the conversation. The case interrupts its session record before
// the source can save a resumable session, then moves the team through the relocation operations.
// The issue keeps one platform session; the new session is the harness's.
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
  if (!facts.from)
    findings.push("the first run recorded no source worker on the requested harness");
  if (!facts.to) findings.push("the second run recorded no worker, so the move is not shown");
  else if (facts.to !== facts.target)
    findings.push(
      `the second run ran on ${facts.to}, not on the worker the team moved to (${facts.target})`,
    );
  if (facts.from && facts.from === facts.to)
    findings.push(`both runs ran on ${facts.from}, so nothing moved`);
  if (facts.placed && facts.from && facts.placed !== facts.from)
    findings.push(`the first run was expected on ${facts.placed} and ran on ${facts.from}`);
  if (!facts.damaged?.after && facts.damaged?.kind !== "sigkill")
    findings.push("the harness's own session record was not interrupted, so no refusal was set up");
  if (!facts.answered)
    findings.push(
      "the turn after the move did not answer with the word that only the conversation held",
    );

  const source = facts.source_session;
  const target = facts.target_session;
  if (!source?.platform_id || source.platform_id !== target?.platform_id)
    findings.push("the issue did not keep the same platform session across the move");
  if (!source?.native_id || !target?.native_id)
    findings.push("the platform did not record a harness session id for both runs");
  const notices = facts.reseeded || [];
  if (!notices.length) {
    if (findings.length || source.native_id !== target.native_id)
      return { verdict: "missing", ok: false, findings: [...findings, "no reseed was recorded"] };
    return {
      verdict: "not_exercised",
      ok: false,
      findings: [
        "the harness resumed the moved session natively, so the story's branch was not exercised",
      ],
    };
  }
  if (source?.native_id === target?.native_id)
    findings.push("the target did not start a new harness session");
  if (!marked(facts))
    findings.push(
      "the target run's transcript does not mark a new session with the worker's reason",
    );
  if (
    !(target?.manifest_version > source?.manifest_version) ||
    target?.manifest_writer !== facts.target ||
    target?.manifest_run !== facts.runs?.[1]?.id
  )
    findings.push("the target run did not write a new manifest for the platform session");

  return { verdict: findings.length ? "missing" : "seeded", ok: findings.length === 0, findings };
}

function marked(facts) {
  return (
    facts.target_start_seq &&
    facts.reseeded?.find((each) => each.seq > facts.target_start_seq && each.text?.trim())
  );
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
    `worker's reason (${JSON.stringify(marked(facts).text)}), and the next turn answered with ` +
    "the word from the conversation."
  );
}

function prove(scenario) {
  const result = spawnSync(process.execPath, ["e2e/real-run.mjs", "prove", scenario], {
    cwd: root,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    timeout: Number(process.env.GREMLET_REAL_CASE_TIMEOUT_MS || 900_000) - 10_000,
    killSignal: "SIGKILL",
  });
  const lines = (result.stdout || "").split("\n");
  for (const line of lines.filter((each) => each.includes(" move hold "))) console.log(line);
  const line = lines.find((each) => each.startsWith("RESULT "));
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
  console.log(`Relocation ${facts.relocation.id} finished at ${facts.relocation.finished_at}.`);
  console.log(
    `Harness sessions: ${facts.source_session?.native_id} → ${facts.target_session?.native_id}; ` +
      `manifest versions: ${facts.source_session?.manifest_version} → ${facts.target_session?.manifest_version}, ` +
      `last written by ${facts.target_session?.manifest_writer}.`,
  );
  for (const run of facts.runs)
    console.log(
      `Run ${run.id}: ${run.outcome} (${run.failed_attempts} retries), ${run.started_at} to ${run.ended_at}` +
        (run.outcome_detail ? ` — ${run.outcome_detail}` : ""),
    );
  for (const event of facts.run_events.filter((each) => each.payload?.code === "attempt_failed"))
    console.log(`${event.occurred_at}: ${event.payload.text}`);
  const verdict = moved(facts);
  if (!verdict.ok) {
    console.error(`US-22.3 [${facts.harness}] not proved: ${verdict.findings.join("; ")}`);
    if (verdict.verdict === "not_exercised") console.log(announce(facts, verdict));
    process.exit(1);
  }
  console.log(announce(facts, verdict));
}
