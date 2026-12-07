// US-22.3: where a harness cannot resume a moved session, the issue continues in a new session
// seeded from the transcript, and the interface marks it.
//
// The nightly runner selects one harness; this case runs the `move` scenario of e2e/real-run.mjs.
// It needs two workers and the source worker's session store (for a harness whose journal is cut).
// The first run puts a word in the conversation. The case interrupts its session record before
// the source can save a resumable session, then moves the team through the relocation operations.
// The issue keeps one platform session; the new session is the harness's.
//
// A native resume is not a pass. It leads to a separate lost-worker leg, whose result can be
// counted explicitly without calling it a native refusal.

import { spawn, spawnSync } from "node:child_process";
import { closeSync, openSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { workerProcess } from "../real-install.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));

/**
 * Whether the story happened: the second run started a new session seeded from the record, the
 * worker said why in a notice the issue shows, and the next turn answered with the word that only
 * the conversation held.
 */
function moveFindings(facts) {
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
  if (!facts.answered)
    findings.push(
      "the turn after the move did not answer with the word that only the conversation held",
    );
  return findings;
}

export function moved(facts) {
  const findings = moveFindings(facts);
  if (!facts.damaged?.after && facts.damaged?.kind !== "sigkill")
    findings.push("the harness's own session record was not interrupted, so no refusal was set up");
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
  checkReseed(facts, findings);
  return { verdict: findings.length ? "missing" : "seeded", ok: findings.length === 0, findings };
}

function checkReseed(facts, findings) {
  const source = facts.source_session;
  const target = facts.target_session;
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
}

export function lostWorker(facts) {
  const findings = moveFindings(facts);
  const source = facts.source_session;
  const target = facts.target_session;
  if (!source?.platform_id || source.platform_id !== target?.platform_id)
    findings.push("the issue did not keep the same platform session across the move");
  if (!facts.lost_native_id || !target?.native_id || facts.lost_native_id === target.native_id)
    findings.push(
      "the target did not start a new harness session distinct from the source journal",
    );
  if (source?.native_id !== null || source?.manifest_version !== 0)
    findings.push("the lost worker had already reported a native session or manifest");
  if (facts.recovery?.outcome !== "forced")
    findings.push("the platform did not end the source run without its worker");
  if (!marked(facts)?.text?.startsWith("the platform has no harness session to resume:"))
    findings.push("the worker did not report a seeded start with nothing to resume");
  if (!facts.runs?.every((run) => facts.usage?.some((usage) => usage.run === run.id)))
    findings.push("both runs must record model usage from the requested harness");
  checkReseed(facts, findings);
  return { ok: findings.length === 0, findings };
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

function prove(scenario, timeout) {
  const result = spawnSync(process.execPath, ["e2e/real-run.mjs", "prove", scenario], {
    cwd: root,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    timeout,
    killSignal: "SIGKILL",
  });
  const lines = (result.stdout || "").split("\n");
  for (const line of lines.filter((each) =>
    / (?:move hold|lost worker signal|lost worker recovery)/.test(each),
  ))
    console.log(line);
  const line = lines.find((each) => each.startsWith("RESULT "));
  if (result.status !== 0 || !line) {
    const reason =
      (result.stderr || "")
        .split("\n")
        .filter((each) => each.startsWith("FAIL "))
        .at(-1)
        ?.replace("FAIL ", "") ||
      (result.error ? result.error.message : "the run produced no result");
    throw new Error(reason);
  }
  return JSON.parse(line.slice("RESULT ".length));
}

function recordMove(facts) {
  console.log(`Relocation ${facts.relocation.id} finished at ${facts.relocation.finished_at}.`);
  console.log(
    `Harness sessions: ${facts.source_session?.native_id ?? facts.lost_native_id} → ${facts.target_session?.native_id}; ` +
      `manifest versions: ${facts.source_session?.manifest_version} → ${facts.target_session?.manifest_version}, ` +
      `last written by ${facts.target_session?.manifest_writer}.`,
  );
  for (const run of facts.runs)
    console.log(
      `Run ${run.id}: ${run.outcome} (${run.failed_attempts} retries), ${run.started_at} to ${run.ended_at}` +
        (run.outcome_detail ? ` — ${run.outcome_detail}` : ""),
    );
  for (const event of (facts.run_events ?? []).filter(
    (each) => each.payload?.code === "attempt_failed",
  ))
    console.log(`${event.occurred_at}: ${event.payload.text}`);
}

async function restoreWorker(cli, state, id) {
  try {
    if (workerProcess(cli, state).id === id) return;
  } catch {}
  const log = openSync(join(state, "counted-worker-restart.log"), "a", 0o600);
  try {
    const child = spawn(cli, ["worker", "--state-dir", state, "run"], {
      detached: true,
      stdio: ["ignore", log, log],
      env: {
        PATH: process.env.PATH,
        HOME: process.env.HOME,
        USER: process.env.USER,
        LOGNAME: process.env.LOGNAME || process.env.USER,
        LANG: "en_US.UTF-8",
      },
    });
    await new Promise((done, reject) => {
      child.once("spawn", done);
      child.once("error", reject);
    });
    child.unref();
  } finally {
    closeSync(log);
  }
  for (let attempt = 0; attempt < 20; attempt++) {
    try {
      if (workerProcess(cli, state).id === id) return;
    } catch {}
    await new Promise((done) => setTimeout(done, 250));
  }
  throw new Error("the standing source worker did not restart");
}

async function main() {
  const budget = Number(process.env.GREMLET_REAL_CASE_TIMEOUT_MS || 1_800_000);
  const deadline = Date.now() + budget - 25_000;
  const facts = prove("move", Math.min(840_000, deadline - Date.now()));
  recordMove(facts);
  const verdict = moved(facts);
  if (verdict.ok) {
    console.log(announce(facts, verdict));
    return;
  }
  if (verdict.verdict !== "not_exercised") throw new Error(verdict.findings.join("; "));
  console.log(`US-22.3 [${facts.harness}] leg 1: resumed natively after the move.`);
  const cli = resolve(root, process.env.CARGO_TARGET_DIR || "target", "debug", "gremlet");
  const state = join(process.env.GREMLET_REAL_DIR, "worker");
  const source = workerProcess(cli, state);
  let lost;
  try {
    const remaining = deadline - Date.now();
    if (remaining < 780_000) throw new Error("not enough time remains for the lost-worker leg");
    lost = prove("move-lost-worker", remaining);
  } finally {
    await restoreWorker(cli, state, source.id);
  }
  recordMove(lost);
  for (const usage of lost.usage)
    console.log(
      `${usage.run} model usage #${usage.seq} (${usage.model}): ${usage.input} input, ${usage.cached} cached, ${usage.output} output tokens.`,
    );
  const proof = lostWorker(lost);
  if (!proof.ok) throw new Error(`lost-worker leg: ${proof.findings.join("; ")}`);
  console.log(
    `US-22.3 [${lost.harness}] leg 2: seeded start after a lost worker, not a native refusal. Worker’s reason: ${marked(lost).text}`,
  );
  if (process.env.GREMLET_REAL_COUNT_LOST_WORKER !== "1")
    throw new Error(
      "the lost-worker leg was proved separately and is not enabled for this counted run",
    );
  console.log(
    `Proved US-22.3 [${lost.harness}] by the lost-worker leg: new harness session, conversation notice, and the word from the transcript.`,
  );
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    await main();
  } catch (error) {
    console.error(`Cannot prove US-22.3: ${error.message}`);
    process.exitCode = 1;
  }
}
