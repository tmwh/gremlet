// US-15.8: the adapter contract suite against the pinned harness, through the production adapter.
//
// `node e2e/real-cases/US-15.8.mjs --build` builds each adapter's contract test binary and the
// logging MCP server, with no secret in the environment, and copies them to target/real/.
// Without arguments, the nightly runner's environment selects one harness and the binary runs
// every scenario of the suite on an API-key account. With `GREMLET_REAL_ACCOUNT_HOME` it runs on
// a signed-in account home instead and needs no key. The count comes from the binary's own test
// list, and the case exits zero only when that many tests ran and passed and none was ignored or
// filtered out. `GREMLET_REAL_HARNESS=stub` runs the stub target's binary the same way, with no
// key or model, to prove the wrapper.

import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));
const out = process.env.GREMLET_REAL_CONTRACT_DIR || join(root, "target", "real");
const adapters = {
  stub: { name: "stub", crate: "gremlet-harness" },
  claude: { name: "claude-code", crate: "gremlet-harness-claude-code", key: "ANTHROPIC_API_KEY" },
  codex: { name: "codex", crate: "gremlet-harness-codex", key: "OPENAI_API_KEY" },
  omp: { name: "omp", crate: "gremlet-harness-omp", key: "OPENAI_API_KEY" },
};

function cargo(args) {
  const result = spawnSync("cargo", [...args, "--locked", "--message-format=json"], {
    cwd: root,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "inherit"],
    maxBuffer: 256 * 1024 * 1024,
  });
  if (result.status !== 0) throw new Error(`cargo ${args.join(" ")} failed`);
  return result.stdout
    .split("\n")
    .filter((line) => line.startsWith("{"))
    .map((line) => JSON.parse(line))
    .filter((message) => message.reason === "compiler-artifact" && message.executable);
}

function build() {
  mkdirSync(out, { recursive: true });
  const [shim] = cargo(["build", "-p", "gremlet-harness", "--bin", "gremlet-stub-harness"]);
  copyFileSync(shim.executable, join(out, "gremlet-stub-harness"));
  for (const { name, crate } of Object.values(adapters)) {
    if (!statSync(join(root, "crates", crate, "tests", "contract.rs"), { throwIfNoEntry: false })) {
      console.error(`${crate} has no contract target yet.`);
      continue;
    }
    const test = cargo(["test", "--no-run", "-p", crate, "--test", "contract"]).find(({ target }) =>
      target.kind.includes("test"),
    );
    copyFileSync(test.executable, join(out, `${name}-contract`));
  }
  return 0;
}

function killGroup(pid) {
  try {
    process.kill(-pid, "SIGKILL");
  } catch {}
}

/** The tests a contract binary lists, from its `--list --format terse` output. */
export function listed(output) {
  return output.split("\n").filter((line) => line.endsWith(": test")).length;
}

/**
 * Whether a run of a contract binary counts: it exited zero, every test it lists ran and passed with
 * none failed, ignored or filtered out, and a run on a real harness shows that the harness itself ran
 * — a case that skipped its target, or that finished without a model request, is not a pass. The
 * numbers come from the product's own report, never from the absence of an error.
 */
export function accepted({ status, list, output, harness = "stub" }) {
  const expected = listed(list);
  const summary = output.match(
    /test result: ok\. (\d+) passed; 0 failed; 0 ignored; \d+ measured; 0 filtered out/,
  );
  if (!(status === 0 && expected > 0 && Number(summary?.[1]) === expected)) return false;
  if (harness === "stub") return true;
  if (output.includes("skipped: set GREMLET_CONTRACT_HARNESS")) return false;
  const printed = output.split("\n").filter((line) => /^test [a-z0-9_]+ \.\.\./.test(line)).length;
  const spent = [...output.matchAll(/run ended [^\n]*? (\d+) model requests/g)].reduce(
    (sum, match) => sum + Number(match[1]),
    0,
  );
  return printed === expected && spent >= expected - 2;
}

async function run() {
  const harness = adapters[process.env.GREMLET_REAL_HARNESS];
  if (!harness) return 1;
  const test = join(out, `${harness.name}-contract`);
  if (!statSync(test, { throwIfNoEntry: false })?.isFile()) return 1;
  const list = spawnSync(test, ["--list", "--format", "terse"], {
    cwd: root,
    encoding: "utf8",
    env: { PATH: process.env.PATH },
  });
  if (list.status !== 0) return 1;
  let env = { GREMLET_CONTRACT_SHIM: join(out, "gremlet-stub-harness") };
  if (harness.key) {
    const bin = process.env.GREMLET_REAL_HARNESS_PATH;
    const model = process.env.GREMLET_REAL_MODEL;
    const key = process.env[harness.key];
    // A signed-in account home runs the suite on the machine's own login with no key; S7's
    // second half then reports that it did not run, which the suite treats as a pass.
    const account = process.env.GREMLET_REAL_ACCOUNT_HOME;
    if (!bin || !model || (!key?.trim() && !account)) return 1;
    env = {
      ...env,
      GREMLET_CONTRACT_HARNESS: harness.name,
      GREMLET_CONTRACT_BIN: bin,
      GREMLET_CONTRACT_MODEL: model,
      GREMLET_CONTRACT_MODEL_SMALL: model,
      GREMLET_CONTRACT_MODEL_LARGE: model,
      // Codex raises a subagent's permission prompt reliably only above the lowest effort (1 of 2
      // runs at low, 2 of 2 at medium), and oh-my-pi's lead skips a call it was told to make in the
      // delivery and restore scenarios at low while making it at medium, so both run at medium. The
      // other harnesses keep the effort the runner gives them.
      ...(process.env.GREMLET_REAL_EFFORT
        ? { GREMLET_CONTRACT_EFFORT: process.env.GREMLET_REAL_EFFORT }
        : harness.name === "codex" || harness.name === "omp"
          ? { GREMLET_CONTRACT_EFFORT: "medium" }
          : {}),
      ...(account ? { GREMLET_CONTRACT_ACCOUNT_HOME: account } : {}),
      ...(process.env.GREMLET_REAL_PROVIDER
        ? { GREMLET_CONTRACT_PROVIDER: process.env.GREMLET_REAL_PROVIDER }
        : {}),
      ...(key?.trim() ? { GREMLET_CONTRACT_API_KEY: key } : {}),
    };
  }

  const child = spawn(test, ["--test-threads=1", "--nocapture"], {
    cwd: root,
    detached: true,
    stdio: ["ignore", "pipe", "pipe"],
    env: {
      PATH: process.env.PATH,
      HOME: process.env.HOME,
      TMPDIR: process.env.TMPDIR,
      GREMLET_CONTRACT_REQUIRE: "1",
      ...env,
    },
  });
  let stdout = "";
  let stderr = "";
  child.stdout.setEncoding("utf8").on("data", (chunk) => (stdout += chunk));
  child.stderr.setEncoding("utf8").on("data", (chunk) => (stderr += chunk));
  // The suite needs minutes on a real harness, so the case's own cap follows the runner's
  // `GREMLET_REAL_CASE_TIMEOUT_MS` and stops ten seconds short of it, leaving the runner's kill
  // as the backstop rather than the limit.
  const cap = Math.max(
    10_000,
    Number(process.env.GREMLET_REAL_CASE_TIMEOUT_MS || 120_000) - 10_000,
  );
  const timer = setTimeout(() => killGroup(child.pid), cap);
  const status = await new Promise((resolve) => child.on("close", (code) => resolve(code)));
  clearTimeout(timer);
  killGroup(child.pid);
  const passed = accepted({
    status,
    list: list.stdout,
    output: `${stdout}\n${stderr}`,
    harness: harness.name,
  });
  for (const evidence of stderr.matchAll(
    /: (\d+ model requests, \d+ input, \d+ cached input and \d+ output tokens)/g,
  ))
    console.log(evidence[1]);
  for (const line of stdout.split("\n").filter((line) => /^test result:/.test(line)))
    console.log(line);
  if (!passed) console.error("Cannot prove US-15.8: the suite did not pass with model requests.");
  return passed ? 0 : 1;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = process.argv[2] === "--build" ? build() : await run();
}
