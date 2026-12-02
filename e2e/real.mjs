import { spawnSync } from "node:child_process";
import { accessSync, constants, mkdtempSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, isAbsolute, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const harnesses = [
  {
    binary: "claude",
    key: "ANTHROPIC_API_KEY",
    model: "claude-haiku-4-5-20251001",
    settings: { DISABLE_AUTOUPDATER: "1", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1" },
  },
  { binary: "codex", key: "OPENAI_API_KEY", model: "gpt-6-luna", effort: "low" },
  {
    binary: "omp",
    key: "OPENAI_API_KEY",
    model: "openai/gpt-6-luna",
    effort: "low",
    settings: { PI_SKIP_VERSION_CHECK: "1" },
  },
];
async function main(args) {
  const plan = args.length === 1 && args[0] === "--plan";
  if (args.length && !plan) {
    console.error("Usage: node e2e/real.mjs [--plan]");
    return 1;
  }

  const { registry } = await import("./registry.mjs");
  const ready = [];
  let missing = false;
  for (const { id, tag, waitsFor, needs } of registry) {
    if (tag !== "real") continue;
    if (waitsFor.length) {
      console.error(`Pending ${id}: waits for ${waitsFor.join(", ")}; not run.`);
      continue;
    }
    if (needs) {
      console.error(`Pending ${id}: needs ${needs}; not run.`);
      continue;
    }
    const target = join(root, "e2e", "real-cases", `${id}.mjs`);
    if (!statSync(target, { throwIfNoEntry: false })?.isFile()) {
      console.error(`Cannot run ${id}: missing e2e/real-cases/${id}.mjs.`);
      missing = true;
      continue;
    }
    ready.push({ id, target });
  }
  if (missing) return 1;
  if (!ready.length) console.error("Skipped: no ready real acceptance cases. No real tests ran.");
  if (plan) console.log(`ready=${ready.length > 0}`);
  if (plan || !ready.length) return 0;

  if (harnesses.some(({ key }) => !process.env[key]?.trim())) {
    console.log("Skipped: configure both ANTHROPIC_API_KEY and OPENAI_API_KEY. No real tests ran.");
    return 0;
  }
  const bin = process.env.GREMLET_REAL_BIN_DIR;
  if (!bin || !isAbsolute(bin)) {
    console.error("Set GREMLET_REAL_BIN_DIR to the absolute path of the pinned harness directory.");
    return 1;
  }
  for (const binary of [
    ...harnesses.map((harness) => harness.binary),
    "codex-code-mode-host",
    "codex-exec-server",
    "bwrap",
  ]) {
    try {
      accessSync(join(bin, binary), constants.X_OK);
    } catch {
      console.error(`Missing or non-executable pinned binary: ${binary}.`);
      return 1;
    }
  }

  let failed = false;
  for (const { id, target } of ready) {
    for (const { binary, key, model, effort, settings } of harnesses) {
      const home = mkdtempSync(join(tmpdir(), "gremlet-real-"));
      try {
        const result = spawnSync(process.execPath, [target], {
          cwd: root,
          env: {
            PATH: [bin, process.env.PATH].filter(Boolean).join(delimiter),
            HOME: home,
            TMPDIR: home,
            GREMLET_CONTRACT_HARNESS: binary === "claude" ? "claude-code" : binary,
            GREMLET_REAL_ID: id,
            GREMLET_REAL_HARNESS: binary,
            GREMLET_REAL_HARNESS_PATH: join(bin, binary),
            GREMLET_REAL_MODEL: model,
            ...(effort ? { GREMLET_REAL_EFFORT: effort } : {}),
            ...settings,
            [key]: process.env[key],
          },
          encoding: "utf8",
          stdio: ["ignore", "pipe", "pipe"],
          timeout: Number(process.env.GREMLET_REAL_CASE_TIMEOUT_MS || 120_000),
          killSignal: "SIGKILL",
        });
        const output = [result.stdout ?? "", result.stderr ?? ""].join("");
        const passed = result.status === 0 && !result.error;
        console.log(`${passed ? "Passed" : "Failed"} ${id} [${binary}].`);
        // A case that proves a row by recording what a harness does not do says so in
        // its output, so that verdict never hides behind a bare "Passed".
        for (const line of output.split("\n")) {
          if (/^Recorded absence/.test(line)) console.log(`  ${line}`);
        }
        if (!passed) {
          for (const line of output.split("\n").slice(-20)) {
            if (line.trim()) console.log(`  ${line}`);
          }
        }
        failed ||= !passed;
      } finally {
        rmSync(home, { recursive: true, force: true });
      }
    }
  }
  return failed ? 1 : 0;
}

try {
  process.exitCode = await main(process.argv.slice(2));
} catch {
  console.error("Real acceptance runner failed. Child output and error details are suppressed.");
  process.exitCode = 1;
}
