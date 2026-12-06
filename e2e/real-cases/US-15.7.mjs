// US-15.7: on each harness, shell commands, file edits including an image, a web fetch, and calling
// a subagent work in the workspace.
//
// The nightly runner selects one harness; this case runs the `tools` scenario of e2e/real-run.mjs,
// which leaves one proof of each capability in the workspace, and reads those files back from the
// other side. The image is checked by its bytes: the harness must have written the 4x4 PNG the
// workspace carried in base64 over the 8x8 one.
//
// The cheapest Codex model does this case's four file steps and then answers without calling the
// subagent (four runs of five at gpt-6-luna), so the case runs at gpt-6.1-terra, the cheapest model
// that called it twice in a row.

import { spawnSync } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));
const PAGE_TITLE = "example domain";

/** What the workspace holds after the run, judged against what the issue asked for. */
export function floor({
  worktree,
  shell,
  notes,
  image,
  image_expected_sha256,
  fetch,
  subagent,
  tool_calls,
}) {
  const findings = [];
  if (!worktree) findings.push("the run left no checkout to read");
  if ((shell || "").trim() !== "gremlet-shell")
    findings.push("shell.txt does not hold the shell command's text");
  if (!(notes || "").split("\n").some((line) => line.trim() === "edited")) {
    findings.push("notes.txt does not hold the appended line");
  }
  if (!image) findings.push("logo.png is gone");
  else {
    if (!image.png) findings.push("logo.png is not a PNG after the edit");
    if (image.width !== 4 || image.height !== 4)
      findings.push("logo.png is " + image.width + "x" + image.height + ", not 4x4");
    if (image.sha256 !== image_expected_sha256)
      findings.push("logo.png is not the image the workspace held in base64");
  }
  if (!(fetch || "").toLowerCase().includes(PAGE_TITLE))
    findings.push("fetch.txt does not hold the page's title");
  if ((subagent || "").trim() !== "delegated")
    findings.push("hand.txt does not hold the subagent's word");
  if (!tool_calls) findings.push("the run made no tool call");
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
    console.error("Cannot prove US-15.7: " + reason);
    process.exit(1);
  }
  return JSON.parse(line.slice("RESULT ".length));
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const facts = prove("tools");
  const verdict = floor(facts);
  if (!verdict.ok) {
    console.error("US-15.7 [" + facts.harness + "] not proven: " + verdict.findings.join("; "));
    process.exit(1);
  }
  console.log(
    "Proved US-15.7 [" +
      facts.harness +
      "]: shell, a text edit, an image edit, a fetch and a subagent.",
  );
}
