// US-15.8: the adapter contract suite against the pinned harness, through the production adapter.
//
// `node e2e/real-cases/US-15.8.mjs --build` builds each adapter's contract test binary and the
// logging MCP server, with no secret in the environment, and copies them to target/real/.
// Without arguments, the nightly runner's environment selects one harness and the binary runs
// all eleven scenarios on an API-key account. It exits zero only when every scenario ran and passed.

import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));
const out = join(root, "target", "real");
const scenarios = 11;
const adapters = {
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
    const [test] = cargo(["test", "--no-run", "-p", crate, "--test", "contract"]);
    copyFileSync(test.executable, join(out, `${name}-contract`));
  }
  return 0;
}

function killGroup(pid) {
  try {
    process.kill(-pid, "SIGKILL");
  } catch {}
}

async function run() {
  const harness = adapters[process.env.GREMLET_REAL_HARNESS];
  const bin = process.env.GREMLET_REAL_HARNESS_PATH;
  const model = process.env.GREMLET_REAL_MODEL;
  const key = harness && process.env[harness.key];
  if (!harness || !bin || !model || !key?.trim()) return 1;
  const test = join(out, `${harness.name}-contract`);
  if (!statSync(test, { throwIfNoEntry: false })?.isFile()) return 1;

  const child = spawn(test, ["--test-threads=4"], {
    cwd: root,
    detached: true,
    stdio: ["ignore", "pipe", "ignore"],
    env: {
      PATH: process.env.PATH,
      HOME: process.env.HOME,
      TMPDIR: process.env.TMPDIR,
      GREMLET_CONTRACT_HARNESS: harness.name,
      GREMLET_CONTRACT_REQUIRE: "1",
      GREMLET_CONTRACT_BIN: bin,
      GREMLET_CONTRACT_MODEL: model,
      GREMLET_CONTRACT_MODEL_SMALL: model,
      GREMLET_CONTRACT_MODEL_LARGE: model,
      ...(process.env.GREMLET_REAL_EFFORT
        ? { GREMLET_CONTRACT_EFFORT: process.env.GREMLET_REAL_EFFORT }
        : {}),
      GREMLET_CONTRACT_API_KEY: key,
      GREMLET_CONTRACT_SHIM: join(out, "gremlet-stub-harness"),
    },
  });
  let stdout = "";
  child.stdout.setEncoding("utf8").on("data", (chunk) => (stdout += chunk));
  const timer = setTimeout(() => killGroup(child.pid), 110_000);
  const status = await new Promise((resolve) => child.on("close", (code) => resolve(code)));
  clearTimeout(timer);
  killGroup(child.pid);
  const summary = stdout.match(/test result: ok\. (\d+) passed; 0 failed; 0 ignored/);
  return status === 0 && Number(summary?.[1]) === scenarios ? 0 : 1;
}

process.exitCode = process.argv[2] === "--build" ? build() : await run();
