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
import { binaryCommit, buildProblems, workerExecutable, workerProcess } from "../real-install.mjs";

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
const caseTimeout = Number(process.env.GREMLET_REAL_CASE_TIMEOUT_MS || 900_000);
const binDir = resolve(root, process.env.CARGO_TARGET_DIR || "target", "debug");
const serverBin = join(binDir, "gremlet-server");

if (!["claude", "codex", "omp"].includes(harness)) {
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
  const server = spawn(serverBin, [], {
    env: {
      PATH: "/usr/bin:/bin",
      HOME: join(stateDir, "home"),
      DATABASE_URL: process.env.DATABASE_URL,
      GREMLET_MASTER_KEY: instance.masterKey,
      GREMLET_HOST: "127.0.0.1",
      GREMLET_PORT: String(instance.port),
    },
    stdio: "ignore",
  });
  let launchError;
  server.once("error", (error) => (launchError = error));
  try {
    for (let attempt = 0; attempt < 60; attempt++) {
      if (launchError) throw launchError;
      if (server.exitCode !== null) throw new Error("the platform would not start");
      const health = await fetch(origin + "/healthz")
        .then((r) => (r.ok ? r.json() : null))
        .catch(() => null);
      if (health) return await work(health);
      await new Promise((each) => setTimeout(each, 500));
    }
    throw new Error("the platform did not answer");
  } finally {
    if (server.pid && server.exitCode === null && server.signalCode === null) {
      const stopped = new Promise((done) => server.once("close", done));
      server.kill("SIGTERM");
      await stopped;
    }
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
const started = new Date();
const stamp = started.toISOString().replaceAll(":", "-");
const builds = [];

function record(output, suffix = "") {
  mkdirSync(out, { recursive: true });
  const path = join(out, `${stamp}-${harness}${suffix}.md`);
  writeFileSync(
    path,
    [
      "# Real cases, " + harness + ", " + started.toISOString(),
      "",
      "- source: " + source.sha + (source.dirty ? " (dirty worktree)" : ""),
      ...builds.map(({ label, commit }) => `- ${label} build: ${commit ?? "unavailable"}`),
      "- install: " + stateDir + " on " + origin,
      ...output,
    ].join("\n") + "\n",
  );
  return path;
}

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
  .filter((each) => /^US-\d+\.\d+\.mjs$/.test(each))
  .sort()
  .filter((each) => !only || only.split(",").includes(basename(each, ".mjs")));

if (!cases.length) {
  console.error("no case to run" + (only ? " among " + only : ""));
  process.exit(2);
}

const targetState =
  process.env.GREMLET_REAL_MOVE_TO_STATE || join(resolve(stateDir) + "-b", "worker");
const workers = [
  { state: join(stateDir, "worker"), expected: process.env.GREMLET_REAL_MOVE_FROM },
  { state: targetState, expected: process.env.GREMLET_REAL_MOVE_TO },
];
const preflight = [];
const serverBuild = { label: "server", commit: null };
builds.push(serverBuild);
try {
  serverBuild.commit = binaryCommit(serverBin);
} catch {
  preflight.push("could not read the server build");
}
for (const worker of workers) {
  const label = worker === workers[0] ? "source worker" : "target worker";
  const build = { label, commit: null };
  builds.push(build);
  try {
    const current = workerProcess(join(binDir, "gremlet"), worker.state);
    worker.id = current.id;
    build.label += " " + current.id;
    build.commit = binaryCommit(workerExecutable(current.pid));
    if (worker.expected && worker.expected !== current.id)
      preflight.push(`${label} state belongs to ${current.id}, not ${worker.expected}`);
  } catch (error) {
    preflight.push(`${label}: ${error.message.split("\n")[0]}`);
  }
}
if (workers[0].id && workers[0].id === workers[1].id)
  preflight.push("source and target are the same worker");
preflight.push(...buildProblems(source.sha, builds));
if (!preflight.length) {
  try {
    serverBuild.commit = await withPlatform((health) => health.commit ?? null);
    preflight.push(...buildProblems(source.sha, [serverBuild]));
  } catch {
    preflight.push("could not check the running server build");
  }
}
if (preflight.length) {
  const path = record(
    ["- result: refused before any case ran", "", ...preflight.map((problem) => "- " + problem)],
    "-refused",
  );
  console.error(preflight.join("\n") + "\nThe record is " + path);
  process.exit(2);
}

const caseEnv = {
  ...process.env,
  GREMLET_REAL_HARNESS: harness,
  GREMLET_REAL_DIR: resolve(stateDir),
  GREMLET_REAL_ATTACH: "1",
  GREMLET_REAL_MOVE_FROM: workers[0].id,
  GREMLET_REAL_MOVE_TO: workers[1].id,
  GREMLET_REAL_CASE_TIMEOUT_MS: String(caseTimeout),
};
const rows = [];
for (const each of cases) {
  const id = basename(each, ".mjs");
  const timeout = id === "US-22.3" ? caseTimeout + 900_000 : caseTimeout;
  const model =
    harness === "codex" && ["US-15.7", "US-22.3"].includes(id)
      ? "gpt-6.1-terra"
      : caseEnv.GREMLET_REAL_MODEL;
  const effort = id === "US-15.8" && harness !== "claude" ? "medium" : caseEnv.GREMLET_REAL_EFFORT;
  const from = new Date().toISOString();
  console.log("\n=== " + id + " ===");
  const result = spawnSync(process.execPath, [join(root, "e2e/real-cases", each)], {
    cwd: root,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    timeout,
    killSignal: "SIGKILL",
    env: {
      ...caseEnv,
      GREMLET_REAL_CASE_TIMEOUT_MS: String(timeout),
      GREMLET_REAL_MODEL: model,
      ...(effort ? { GREMLET_REAL_EFFORT: effort } : {}),
    },
  });
  const to = new Date().toISOString();
  const stdout = (result.stdout || "").trim();
  const stderr = (result.stderr || "").trim();
  for (const line of stdout.split("\n").filter(Boolean)) console.log(line);
  const failure =
    stderr
      .split("\n")
      .filter((line) => line.startsWith("Cannot prove") || /not prove[dn]/.test(line))
      .at(-1) || result.error?.message;
  if (result.status !== 0 && failure) console.log(failure);
  const spent = id === "US-15.8" ? {} : await usage(from, to);
  rows.push({
    id,
    model,
    effort: effort || "default",
    ok: result.status === 0 && (id === "US-15.8" || spent.records > 0),
    lines: stdout.split("\n").filter(Boolean),
    failure: failure || (id !== "US-15.8" && !spent.records ? "No platform usage recorded." : null),
    seconds: Math.round((new Date(to) - new Date(from)) / 1000),
    ...spent,
  });
}

const proved = rows.filter((row) => row.ok).length;
const path = record([
  "- harness: " + harness + " " + version() + " at " + process.env.GREMLET_REAL_HARNESS_PATH,
  "- model: " +
    process.env.GREMLET_REAL_MODEL +
    " at effort " +
    (process.env.GREMLET_REAL_EFFORT || "default"),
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
  "`records` counts the usage reports the platform recorded in the case's window. The standalone",
  "adapter suite does not use the platform; its own model-request lines are recorded instead.",
  "",
  ...rows.flatMap((row) => [
    "## " + row.id + (row.ok ? "" : " — failed"),
    "",
    `Model: ${row.model}, effort: ${row.effort}.`,
    "",
    ...(row.lines.length ? row.lines : [row.failure || "no result line"]),
    ...(row.failure && row.lines.length ? ["", row.failure] : []),
    "",
  ]),
]);
console.log("\n" + proved + " of " + rows.length + " proved; the record is " + path);
process.exit(proved === rows.length ? 0 : 1);
