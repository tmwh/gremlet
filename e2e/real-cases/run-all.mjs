// The rehearsal: one command that runs every real case for one harness, one case at a time, and
// writes the dated record a counted run is read from.
//
//   node e2e/real-cases/run-all.mjs --harness omp --state /path/to/state --out /path/to/runs
//
// Every variable a case needs is inherited from the shell that starts it (the install's environment
// file); this script adds nothing and touches no login. It runs the cases in name order, never two
// at once, and after each one asks the platform how many usage reports that window recorded, so a
// case that skipped its model turn instead of proving it is visible in the record.

import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));

/** A flag's value, or the environment's, or the fallback. */
function option(name, variable, fallback) {
  const index = process.argv.indexOf("--" + name);
  if (index > 0) return process.argv[index + 1];
  return process.env[variable]?.trim() || fallback;
}

const harness = option("harness", "GREMLET_REAL_HARNESS");
const stateDir = option("state", "GREMLET_REAL_STATE");
const out = resolve(
  option("out", "GREMLET_REAL_RUNS", join(process.env.HOME || ".", "gremlet-real-runs")),
);
const only = option("only", "GREMLET_REAL_ONLY");

if (!harness) {
  console.error("--harness is required: claude, codex, or omp");
  process.exit(2);
}
if (!stateDir || !existsSync(join(stateDir, "instance.json"))) {
  console.error(
    "--state must name the standing install's state directory (the one holding instance.json)",
  );
  process.exit(2);
}
for (const name of ["DATABASE_URL", "GREMLET_REAL_MODEL", "GREMLET_REAL_HARNESS_PATH"]) {
  if (!process.env[name]?.trim()) {
    console.error(name + " is not set: start this from the install's environment file");
    process.exit(2);
  }
}

const instance = JSON.parse(readFileSync(join(stateDir, "instance.json"), "utf8"));
const origin = "http://127.0.0.1:" + instance.port;

/** One call on the install, as the member the state's token belongs to. */
async function call(name, input = {}) {
  const query = new URLSearchParams(
    Object.entries(input)
      .filter(([, value]) => value !== undefined && value !== null)
      .map(([key, value]) => [key, String(value)]),
  );
  // The usage summary answers on the collection itself, not on a member of it.
  const route = name === "usage.summary" ? "/v1/usage" : "/v1/" + name.replaceAll(".", "/");
  const response = await fetch(origin + route + (query.size ? "?" + query : ""), {
    headers: {
      Authorization: "Bearer " + instance.token,
      "Gremlet-Organization": instance.org,
    },
  });
  const body = await response.json().catch(() => ({}));
  if (!response.ok)
    throw new Error(name + " answered " + response.status + ": " + JSON.stringify(body));
  return body;
}

/** The platform, up for one question: the cases start and stop it themselves. */
async function withPlatform(work) {
  const server = spawn(
    process.env.GREMLET_REAL_SERVER ||
      resolve(root, process.env.CARGO_TARGET_DIR || "target", "debug", "gremlet-server"),
    [],
    {
      env: {
        PATH: "/usr/bin:/bin",
        HOME: join(stateDir, "home"),
        DATABASE_URL: process.env.DATABASE_URL,
        GREMLET_MASTER_KEY: instance.masterKey,
        GREMLET_HOST: "127.0.0.1",
        GREMLET_PORT: String(instance.port),
      },
      stdio: "ignore",
    },
  );
  try {
    for (let attempt = 0; attempt < 60; attempt++) {
      if (
        await fetch(origin + "/healthz").then(
          (r) => r.ok,
          () => false,
        )
      )
        return await work();
      if (server.exitCode !== null) throw new Error("the platform would not start");
      await new Promise((each) => setTimeout(each, 500));
    }
    throw new Error("the platform did not answer");
  } finally {
    server.kill("SIGTERM");
  }
}

/** The usage the platform recorded in one case's window. */
async function usage(from, to) {
  try {
    const summary = await withPlatform(() =>
      call("usage.summary", {
        project_id: instance.project,
        from,
        to,
        limit: 1,
      }),
    );
    const [sum] = summary.items || [];
    return {
      records: sum?.records ?? 0,
      input_tokens: sum?.input_tokens ?? 0,
      cached_input_tokens: sum?.cached_input_tokens ?? 0,
      output_tokens: sum?.output_tokens ?? 0,
      cost_estimated: sum?.cost_estimated ?? null,
    };
  } catch (error) {
    console.error("no usage for " + from + " to " + to + ": " + error.message);
    return { error: error.message };
  }
}

const version = () => {
  const result = spawnSync(process.env.GREMLET_REAL_HARNESS_PATH, ["--version"], {
    encoding: "utf8",
    timeout: 30_000,
  });
  return ((result.stdout || "") + (result.stderr || "")).trim().split("\n")[0] || "unknown";
};

const source = {
  sha: spawnSync("git", ["rev-parse", "HEAD"], { cwd: root, encoding: "utf8" }).stdout?.trim(),
  dirty: Boolean(
    spawnSync("git", ["status", "--porcelain"], { cwd: root, encoding: "utf8" }).stdout?.trim(),
  ),
};

if (
  await fetch(origin + "/healthz").then(
    (r) => r.ok,
    () => false,
  )
) {
  console.error(
    "the install's platform is already running on " +
      origin +
      ": the cases start it themselves, so stop it first",
  );
  process.exit(2);
}

const cases = readdirSync(join(root, "e2e/real-cases"))
  .filter((each) => each.endsWith(".mjs") && !each.endsWith(".test.mjs"))
  .sort()
  .filter((each) => !only || only.split(",").includes(basename(each, ".mjs")));

if (!cases.length) {
  console.error("no case to run" + (only ? " among " + only : ""));
  process.exit(2);
}

const started = new Date();
const rows = [];
for (const each of cases) {
  const id = basename(each, ".mjs");
  const from = new Date().toISOString();
  console.log("\n=== " + id + " ===");
  const result = spawnSync(process.execPath, [join(root, "e2e/real-cases", each)], {
    cwd: root,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    timeout: 900_000,
    killSignal: "SIGKILL",
    env: process.env,
  });
  const to = new Date().toISOString();
  const stdout = (result.stdout || "").trim();
  const stderr = (result.stderr || "").trim();
  for (const line of stdout.split("\n").filter(Boolean)) console.log(line);
  const failure = stderr
    .split("\n")
    .filter((line) => line.startsWith("Cannot prove") || line.includes("not proven"))
    .at(-1);
  if (result.status !== 0 && failure) console.log(failure);
  const spent = await usage(from, to);
  rows.push({
    id,
    ok: result.status === 0,
    line: stdout.split("\n").filter(Boolean).at(-1) || failure || "no result line",
    failure: failure || null,
    seconds: Math.round((new Date(to) - new Date(from)) / 1000),
    ...spent,
  });
}

mkdirSync(out, { recursive: true });
const day = started.toISOString().slice(0, 10);
const path = join(out, day + "-" + harness + ".md");
const proved = rows.filter((row) => row.ok).length;
const record = [
  "# Real cases, " + harness + ", " + started.toISOString(),
  "",
  "- source: " + source.sha + (source.dirty ? " (dirty worktree)" : ""),
  "- harness: " + harness + " " + version() + " at " + process.env.GREMLET_REAL_HARNESS_PATH,
  "- model: " +
    process.env.GREMLET_REAL_MODEL +
    " at effort " +
    (process.env.GREMLET_REAL_EFFORT || "default"),
  "- install: " + stateDir + " on " + origin,
  "- result: " + proved + " of " + rows.length + " proved",
  "",
  "| case | result | records | input | output | seconds |",
  "| --- | --- | --- | --- | --- | --- |",
  ...rows.map(
    (row) =>
      "| " +
      row.id +
      " | " +
      (row.ok ? "proved" : "failed") +
      " | " +
      (row.records ?? "-") +
      " | " +
      (row.input_tokens ?? "-") +
      " | " +
      (row.output_tokens ?? "-") +
      " | " +
      row.seconds +
      " |",
  ),
  "",
  "`records` counts the usage reports the platform recorded in the case's window: a case that",
  "reported none did not spend a model turn.",
  "",
  ...rows.flatMap((row) => [
    "## " + row.id + (row.ok ? "" : " — failed"),
    "",
    row.line,
    ...(row.failure && row.failure !== row.line ? ["", row.failure] : []),
    "",
  ]),
].join("\n");
writeFileSync(path, record);
console.log("\n" + proved + " of " + rows.length + " proved; the record is " + path);
process.exit(proved === rows.length ? 0 : 1);
