// US-20.7: on each of the three pinned harnesses, a compaction is reported as an event, or its
// absence is shown as the spike recorded it, and the standing context is in force on the next turn.
//
// Codex is expected to record the absence rather than prove the row: the spike found that
// its cheapest model will not grow a session past a threshold above its opening context, so
// the release notes carry that as a known limit (docs/release.md).
//
// The nightly runner selects one harness; this case runs the `compaction` scenario of
// e2e/real-run.mjs. The team carries a threshold the harness honours, an issue fills the session
// with long command output, and the turn after the compaction is asked for the codeword that only
// the standing context holds.

import { spawnSync } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));

/**
 * What the spike's live runs recorded for each harness at the model and effort the nightly pins:
 * `compacts` where a session was grown past a threshold and the harness reported it, `absent`
 * where the pinned model cannot grow a prompt past the harness's own opening context. An absence
 * is reported as recorded, never counted as proof.
 */
export const RECORDED = { claude: "compacts", omp: "compacts", codex: "absent" };

export const ABSENCE =
  "the spike's live runs recorded no compaction for this harness at the pinned model and effort, " +
  "because that model's long command output is cut down before it reaches the session and one " +
  "prompt cannot grow it past a threshold above the harness's opening context";

/**
 * Whether a compaction was proven: the harness reported it on its own or at the team's threshold,
 * the standing context's fate is recorded after it, and the next turn answered from that context.
 * A harness the spike recorded as not compacting passes with `absent` instead, which is reported.
 */
export function compaction({ harness, compactions, compactions_seen, restored, answered }) {
  const reported = (compactions_seen || []).length > 0 || compactions > 0;
  if (!reported) {
    if (RECORDED[harness] === "absent") return { verdict: "absent", ok: true, findings: [] };
    return {
      verdict: "missing",
      ok: false,
      findings: [
        "no compaction was reported, and the spike's live runs recorded one at this model and effort",
      ],
    };
  }
  const findings = [];
  if (
    !(restored || []).some(
      (event) => event.outcome === "in_force" || event.outcome === "redelivered",
    )
  ) {
    findings.push(
      "the compaction has no context.restored event, so the standing context's fate is unrecorded",
    );
  }
  if (!answered)
    findings.push(
      "the turn after the compaction did not answer with the standing context's codeword",
    );
  return { verdict: findings.length ? "missing" : "proven", ok: findings.length === 0, findings };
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
    console.error("Cannot prove US-20.7: " + reason);
    process.exit(1);
  }
  return JSON.parse(line.slice("RESULT ".length));
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const facts = prove("compaction");
  const verdict = compaction(facts);
  if (!verdict.ok) {
    console.error("US-20.7 [" + facts.harness + "] not proven: " + verdict.findings.join("; "));
    process.exit(1);
  }
  if (verdict.verdict === "absent") {
    console.log("Recorded absence US-20.7 [" + facts.harness + "]: " + ABSENCE + ".");
  } else {
    console.log(
      "Proved US-20.7 [" +
        facts.harness +
        "]: " +
        facts.compactions_seen.length +
        " compaction event(s), the standing context restored, and the next turn answered from it.",
    );
  }
}
