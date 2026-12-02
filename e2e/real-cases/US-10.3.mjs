// US-10.3: on each harness, the lead calls each subagent and the session attributes every event to
// the right agent.
//
// The nightly runner selects one harness; this case runs the `roster` scenario of e2e/real-run.mjs
// on a platform with two named roster subagents, and reads back the issue's session and transcript.
// It exits zero only when the lead called both by name, each call has a session agent of its own,
// that agent produced events, and every event that names an agent names one of the session's.

import { spawnSync } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));

/**
 * What the session and the transcript prove about attribution: every roster agent named in the
 * issue was called, each call was answered by a session agent of its own, and no event names an
 * agent outside the session.
 */
export function attribution({ roster, agents, events }) {
  const findings = [];
  const byId = new Map(agents.map((agent) => [agent.id, agent]));
  const attributed = events.filter((event) => event.agent && byId.has(event.agent));
  const unknown = [
    ...new Set(events.filter((e) => e.agent && !byId.has(e.agent)).map((e) => e.agent)),
  ];
  if (!roster.length) findings.push("the team has no roster");
  if (unknown.length)
    findings.push("events name agents the session does not hold: " + unknown.join(", "));
  if (!agents.some((agent) => agent.kind === "lead")) findings.push("the session has no lead");
  if (!attributed.length) findings.push("no event names an agent");

  const own = new Set(["message", "reasoning", "tool.call", "tool.result"]);
  for (const { handle } of roster) {
    const call = events.find(
      (event) => event.kind === "subagent.started" && event.handle === handle,
    );
    if (!call) {
      findings.push("the lead never called " + handle);
      continue;
    }
    const agent = call.native_ref
      ? agents.find((candidate) => candidate.native_ref === "subagent:" + call.native_ref)
      : undefined;
    if (!agent) {
      findings.push(handle + "'s call has no session agent of its own");
      continue;
    }
    if (agent.kind !== "subagent") findings.push(handle + "'s session agent is not a subagent");
    if (!attributed.some((event) => event.agent === agent.id && own.has(event.kind))) {
      findings.push(handle + " produced no event of its own");
    }
  }
  return {
    ok: findings.length === 0,
    findings,
    called: roster.filter((entry) =>
      events.some((event) => event.kind === "subagent.started" && event.handle === entry.handle),
    ).length,
    agents: attributed.length,
  };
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
    console.error("Cannot prove US-10.3: " + reason);
    process.exit(1);
  }
  return JSON.parse(line.slice("RESULT ".length));
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const facts = prove("roster");
  const verdict = attribution(facts);
  if (!verdict.ok) {
    console.error("US-10.3 [" + facts.harness + "] not proven: " + verdict.findings.join("; "));
    process.exit(1);
  }
  console.log(
    "Proved US-10.3 [" +
      facts.harness +
      "]: " +
      verdict.called +
      " named subagents called, " +
      verdict.agents +
      " events attributed to the session's agents.",
  );
}
