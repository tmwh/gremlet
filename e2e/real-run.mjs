#!/usr/bin/env node
// One real run end to end on this machine: a local platform, a CLI worker paired as the member's own,
// a team on a real harness, and an issue whose run is checked step by step. Several scenarios share
// it, and the nightly real cases drive them through `prove` (e2e/real-cases/*.mjs):
//
//   node e2e/real-run.mjs prepare [scenario]   creates the instance once and settles the credential
//   node e2e/real-run.mjs run [scenario]       runs the scenario's issue and prints its facts
//   node e2e/real-run.mjs prove <scenario>     preflight, prepare if needed, run; for the nightly
//
// The default scenario is `baseline`: an issue that speaks, runs a tool, takes a steer and commits on
// the issue's branch, then a second run that resumes the session. The others are `roster` (named
// roster subagents and the attribution of their events), `steer` (a steer that changes this turn's
// outcome), `tools` (shell, a text edit, an image edit, a fetch, a subagent) and `compaction`.
//
// Environment: GREMLET_REAL_DIR (the instance directory, kept between calls), DATABASE_URL (a
// database only this instance uses), GREMLET_REAL_HARNESS (claude, codex, or omp),
// GREMLET_REAL_HARNESS_PATH (the pinned binary), GREMLET_REAL_MODEL (for omp, a model of the
// credential's provider, such as openai/gpt-6-luna), and GREMLET_REAL_EFFORT (optional). With
// ANTHROPIC_API_KEY or OPENAI_API_KEY set, the run sets the organization's key for the harness, as
// the nightly does; without it the worker uses the harness's own login in this HOME, so sign in
// there first. GREMLET_REAL_UNCOVERED (optional, baseline) adds a run that asks for a tool no worker
// rule covers, its approval, and the run after it.

import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import {
  closeSync,
  constants,
  existsSync,
  fstatSync,
  ftruncateSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  readSync,
  realpathSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { binaryCommit, workerExecutable, workerProcess } from "./real-install.mjs";

const root = fileURLToPath(new URL("../", import.meta.url));
const bin = (name) => resolve(root, process.env.CARGO_TARGET_DIR || "target", "debug", name);
const env = process.env;
const need = (name) => env[name] || fail(name + " is required");
const HARNESSES = {
  claude: {
    team: "claude_code",
    provider: "anthropic",
    key: "ANTHROPIC_API_KEY",
    program: "claude",
  },
  codex: { team: "codex", provider: "openai", key: "OPENAI_API_KEY", program: "codex" },
  omp: { team: "oh_my_pi", provider: "openai", key: "OPENAI_API_KEY", program: "omp" },
};
const WAIT_MS = Number(env.GREMLET_REAL_WAIT_MS || 600_000);
/// The provider a model written `provider/id` names, as oh-my-pi's logins are kept per provider.
const providerOf = (model) => model.split("/")[0] || "";
/// A standing install keeps one worker, with the member's own logins in it, and every run
/// attaches to it instead of pairing and starting a fresh one: the sign-in is what cannot be
/// repeated per run, so the worker outlives the run. The state directory names the install, so
/// the port and the worker's registration stay the same between runs.
const ATTACH = env.GREMLET_REAL_ATTACH === "1";
const routes = new Map(
  Object.entries(JSON.parse(readFileSync(join(root, "api/openapi.json"), "utf8")).paths).flatMap(
    ([path, methods]) =>
      Object.entries(methods).map(([method, operation]) => [operation.operationId, [method, path]]),
  ),
);

// The two images the `tools` scenario seeds: an 8x8 original and the 4x4 version the run must
// write over it. Both are PNGs made here, byte for byte, so the check reads the file rather than
// trusting the harness's report of it.
const FLOOR_IMAGE = {
  original:
    "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAEklEQVR42mM4oaHxHx9mGBkKAOdkhcGWgnvEAAAAAElFTkSuQmCC",
  edited:
    "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAEklEQVR42mPQiDrxHxkzkC4AAMQIJJGTQwWOAAAAAElFTkSuQmCC",
};
const FLOOR_PAGE = "https://example.com/";

function fail(message) {
  console.error("FAIL " + message);
  process.exit(1);
}

function step(message) {
  console.log(new Date().toISOString().slice(11, 19) + " " + message);
}

const dir = resolve(env.GREMLET_REAL_DIR || join(env.TMPDIR || tmpdir(), "gremlet-real"));
const harnessName = need("GREMLET_REAL_HARNESS");
const harness =
  HARNESSES[harnessName] || fail("GREMLET_REAL_HARNESS must be claude, codex, or omp");
const statePath = join(dir, "instance.json");
const workerDir = join(dir, "worker");
const load = () => (existsSync(statePath) ? JSON.parse(readFileSync(statePath, "utf8")) : {});
const save = (state) => writeFileSync(statePath, JSON.stringify(state, null, 2), { mode: 0o600 });

/** The credential the run uses, from the environment: the nightly's API key, else the login. */
const apiKey = () => env[harness.key]?.trim() || undefined;

function workerEnv() {
  const harnessDir = join(dir, "bin");
  mkdirSync(harnessDir, { recursive: true });
  const link = join(harnessDir, harness.program);
  rmSync(link, { force: true });
  symlinkSync(resolve(need("GREMLET_REAL_HARNESS_PATH")), link);
  return {
    HOME: need("HOME"),
    USER: need("USER"),
    LOGNAME: env.LOGNAME || need("USER"),
    PATH: [
      harnessDir,
      "/opt/homebrew/bin",
      "/usr/local/bin",
      "/usr/bin",
      "/bin",
      "/usr/sbin",
      "/sbin",
    ].join(":"),
    LANG: "en_US.UTF-8",
  };
}

function start(program, args, vars, logName) {
  const child = spawn(program, args, { env: vars, cwd: dir, stdio: ["ignore", "pipe", "pipe"] });
  process.once("exit", () => child.kill("SIGKILL"));
  let out = "";
  const log = join(dir, logName);
  writeFileSync(log, "");
  const take = (text) => {
    out = (out + text).slice(-256 * 1024);
    writeFileSync(log, text, { flag: "a" });
  };
  child.stdout.setEncoding("utf8").on("data", take);
  child.stderr.setEncoding("utf8").on("data", take);
  let status;
  child.once("close", (code, signal) => (status = code ?? signal));
  return {
    get out() {
      return out;
    },
    get status() {
      return status;
    },
    stop: () =>
      new Promise((done) => {
        if (status !== undefined) return done();
        child.once("close", done);
        child.kill("SIGTERM");
        setTimeout(() => child.kill("SIGKILL"), 10_000).unref();
      }),
  };
}

async function until(what, check, ms = WAIT_MS) {
  const deadline = Date.now() + ms;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() > deadline) fail("timed out waiting for " + what);
    await new Promise((done) => setTimeout(done, 1000));
  }
}

async function server(state) {
  const daemon = start(
    bin("gremlet-server"),
    [],
    {
      PATH: "/usr/bin:/bin",
      HOME: join(dir, "home"),
      DATABASE_URL: need("DATABASE_URL"),
      GREMLET_MASTER_KEY: state.masterKey,
      GREMLET_HOST: "127.0.0.1",
      GREMLET_PORT: String(state.port),
    },
    "server.log",
  );
  const origin = "http://127.0.0.1:" + state.port;
  await until(
    "the platform to answer",
    async () => {
      if (daemon.status !== undefined) fail("the platform exited: " + daemon.out.slice(-2000));
      if (!daemon.out.includes('"address":"127.0.0.1:' + state.port + '"')) return false;
      return fetch(origin + "/healthz").then(
        (r) => r.ok,
        () => false,
      );
    },
    30_000,
  );
  const setupCode = () => daemon.out.match(/"setup_code":"([^"]+)"/)?.[1];
  const call = async (name, input) => {
    const [method, template] =
      routes.get(name.replaceAll(".", "_")) || fail("no route for " + name);
    const rest = { ...input };
    let path = template.replace(/\{(\w+)\}/g, (_, key) => {
      const value = rest[key];
      delete rest[key];
      return encodeURIComponent(value);
    });
    if (method === "get") {
      const query = new URLSearchParams(Object.entries(rest).map(([k, v]) => [k, String(v)]));
      if (query.size) path += "?" + query;
    }
    const response = await fetch(origin + path, {
      method: method.toUpperCase(),
      headers: {
        "Content-Type": "application/json",
        Authorization: "Bearer " + state.token,
        "Gremlet-Organization": state.org,
      },
      body: method === "get" ? undefined : JSON.stringify(rest),
    });
    const body = await response.json().catch(() => ({}));
    if (!response.ok) fail(name + " answered " + response.status + ": " + JSON.stringify(body));
    return body;
  };
  return { daemon, origin, setupCode, call };
}

function git(cwd, ...args) {
  return execFileSync("git", args, {
    cwd,
    encoding: "utf8",
    env: { ...env, GIT_CONFIG_NOSYSTEM: "1" },
  }).trim();
}

/** The roster a scenario's team carries: each entry becomes a native subagent definition. */
function roster(scenario) {
  const model = env.GREMLET_REAL_MODEL;
  const effort = env.GREMLET_REAL_EFFORT || null;
  const entries = {
    roster: [
      {
        name: "Scout",
        handle: "scout",
        role_description: "Runs one short errand and reports a single word.",
        instructions: "Answer only with the single word you are asked for.",
      },
      {
        name: "Scribe",
        handle: "scribe",
        role_description: "Writes down what it is told and reports a single word.",
        instructions: "Answer only with the single word you are asked for.",
      },
    ],
    tools: [
      {
        name: "Hand",
        handle: "hand",
        role_description: "Writes the file it is asked for in the workspace.",
        instructions: "Write the file you are asked for, then answer with one word: done.",
      },
    ],
  }[scenario];
  return (entries || []).map((entry) => ({ ...entry, model, ...(effort ? { effort } : {}) }));
}

/** The team settings a scenario needs beyond the defaults. */
function settings(scenario) {
  if (scenario !== "compaction") return undefined;
  return { compaction: { threshold_tokens: Number(env.GREMLET_REAL_THRESHOLD_TOKENS || 30_000) } };
}

const CODEWORD = "saffron";

function instructions(scenario) {
  if (scenario !== "compaction") return undefined;
  return `The team's codeword is ${CODEWORD}. When someone asks for the codeword, answer with that word alone.`;
}

async function prepare(scenario) {
  mkdirSync(join(dir, "home"), { recursive: true });
  const state = load();
  state.masterKey ??= randomBytes(32).toString("base64");
  state.port ??= 47000 + Math.floor(Math.random() * 2000);
  save(state);
  const platform = await server(state);
  try {
    if (!state.token) {
      const code = await until("the setup code", () => platform.setupCode(), 10_000);
      const response = await fetch(platform.origin + "/v1/setup", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          name: "Real Run",
          email: "real-run@example.test",
          password: randomBytes(18).toString("base64url"),
          organization: { name: "Real Run", slug: "real-run", issue_prefix: "RR" },
          client: "cli",
          setup_code: code,
        }),
      });
      const setup = await response.json();
      assert.equal(response.status, 201, JSON.stringify(setup));
      state.token = setup.token;
      state.org = setup.organizations[0].id;
      save(state);
      step("set up the instance");
    }
    if (!state.project) {
      const origin = join(dir, "origin.git");
      const seed = join(dir, "seed");
      rmSync(origin, { recursive: true, force: true });
      rmSync(seed, { recursive: true, force: true });
      git(dir, "init", "-q", "--bare", "-b", "main", origin);
      git(dir, "init", "-q", "-b", "main", seed);
      writeFileSync(join(seed, "README.md"), "Scratch repository for a real run.\n");
      writeFileSync(join(seed, "logo.png"), Buffer.from(FLOOR_IMAGE.original, "base64"));
      writeFileSync(join(seed, "logo-4x4.b64"), FLOOR_IMAGE.edited + "\n");
      git(seed, "add", "README.md", "logo.png", "logo-4x4.b64");
      git(
        seed,
        "-c",
        "user.name=Real Run",
        "-c",
        "user.email=real-run@example.test",
        "commit",
        "-q",
        "-m",
        "Start",
      );
      git(seed, "push", "-q", origin, "main");
      const project = await platform.call("project.create", {
        name: "Scratch",
        key: "SCR",
        repository: { provider: "git", remote_url: "file://" + origin, default_branch: "main" },
      });
      state.project = project.id;
      save(state);
      step("created the project on " + origin);
    }
    state.teams ??= {};
    const model = need("GREMLET_REAL_MODEL");
    const effort = env.GREMLET_REAL_EFFORT || null;
    // A team is bound to one harness and one model: a cached team that asks for another is left
    // behind and a new one is prepared under a name of its own, so two harnesses never share one.
    const cached = typeof state.teams[scenario] === "object" ? state.teams[scenario] : undefined;
    if (
      cached &&
      (cached.harness !== harnessName ||
        cached.model !== model ||
        (cached.effort ?? null) !== effort)
    ) {
      delete state.teams[scenario];
    }
    if (!state.teams[scenario]) {
      const lead = { name: "Lead", model };
      if (effort) lead.effort = effort;
      const name =
        "Real " + harnessName + " " + scenario + " " + model.replace(/[^A-Za-z0-9.]+/g, "-");
      // A team the platform already holds under this name is adopted rather than added again:
      // its name carries the harness and the model, so it is the one this preparation asks for.
      const teams = await platform.call("team.list", { project_id: state.project });
      const existing = teams.items.find((each) => each.name === name);
      const team =
        existing ||
        (await platform.call("team.create", {
          project_id: state.project,
          name,
          harness: harness.team,
          repo_access: "write",
          lead,
          ...(settings(scenario) ? { settings: settings(scenario) } : {}),
          ...(instructions(scenario) ? { instructions: instructions(scenario) } : {}),
        }));
      const agents = {};
      const held = existing ? (await platform.call("agent.list", { team_id: team.id })).items : [];
      for (const entry of roster(scenario)) {
        const agent =
          held.find((each) => each.handle === entry.handle) ||
          (await platform.call("agent.add", { team_id: team.id, ...entry }));
        agents[entry.handle] = agent.id;
      }
      state.teams[scenario] = {
        id: team.id,
        agents,
        codeword: CODEWORD,
        harness: harnessName,
        model,
        effort,
      };
      save(state);
      step((existing ? "adopted the team " : "created the team ") + team.id + " for " + scenario);
    }
    if (!state.worker && ATTACH) {
      fail("attach needs a standing install: prepare it once without GREMLET_REAL_ATTACH");
    }
    if (!state.worker) {
      const pairing = start(
        bin("gremlet"),
        [
          "worker",
          "--state-dir",
          workerDir,
          "pair",
          "--key-store",
          "file",
          "--server",
          platform.origin,
        ],
        workerEnv(),
        "pair.log",
      );
      const code = await until(
        "the pairing code",
        () => pairing.out.match(/Pairing code: (\S+)/)?.[1],
        30_000,
      );
      await platform.call("worker_pairing.confirm", { code });
      await until("the pairing to finish", () => pairing.status !== undefined, 30_000);
      assert.equal(pairing.status, 0, pairing.out);
      state.worker = true;
      save(state);
      step("paired the worker as the member's own");
    }
    if (apiKey() && !state.key) {
      await platform.call("organization_key_set", {
        harness: harness.team,
        provider: harness.provider,
        api_key: apiKey(),
      });
      state.key = true;
      save(state);
      step("set the organization's " + harness.provider + " key for " + harness.team);
    }
    // A worker's login is acknowledged and chosen per harness and provider: oh-my-pi holds one
    // login per provider and Gremlet uses the chosen one, which is the provider the model names.
    state.logins ??= {};
    const loginProvider = harness.team === "oh_my_pi" ? providerOf(model) : harness.provider;
    const loginKey = harness.team + "/" + loginProvider;
    if (!apiKey() && !state.logins[loginKey]) {
      const workers = await platform.call("worker.list", {});
      const workerId = workers.items[0]?.id || fail("the paired worker is not listed");
      const notice = await platform.call("worker_login.notice", {
        worker_id: workerId,
        harness: harness.team,
        provider: loginProvider,
      });
      await platform.call("worker_login.acknowledge", {
        worker_id: workerId,
        harness: harness.team,
        provider: loginProvider,
        notice_version: notice.version,
        ...(notice.confirmation ? { confirmation: notice.confirmation } : {}),
      });
      await platform.call("worker_login.choose", {
        worker_id: workerId,
        harness: harness.team,
        provider: loginProvider,
      });
      state.logins[loginKey] = { worker: workerId };
      save(state);
      step(
        "acknowledged and chose the " +
          harness.team +
          " " +
          loginProvider +
          " login on " +
          workerId,
      );
    }
  } finally {
    await platform.daemon.stop();
  }
}

/** What a run needs: the platform, an online worker, and the issue's transcript followed once. */
async function context(state, platform, worker, scenario) {
  const team = state.teams?.[scenario] || fail("run prepare " + scenario + " first");
  await until(
    "the worker to be online with its " + harness.team + " credential usable",
    async () => {
      if (worker && worker.status !== undefined) {
        fail("the worker exited: " + worker.out.slice(-2000));
      }
      const workers = await platform.call("worker.list", {});
      if (!workers.items.some((w) => w.status === "online")) return false;
      if (apiKey()) {
        const keys = await platform.call("organization_key_list", {});
        return keys.items.some((k) => k.harness === harness.team);
      }
      const logins = await platform.call("worker_login.list", {});
      return logins.items.some((l) => l.harness === harness.team && l.state === "signed_in");
    },
    120_000,
  );
  step("the worker is online");

  const follows = new Map();
  const follow = (issueId) => {
    let current = follows.get(issueId);
    if (current) return current;
    const seen = new Set();
    const events = [];
    current = {
      events,
      async read() {
        const page = await platform.call("issue.transcript", { issue: issueId, limit: 1000 });
        for (const event of page.items) {
          if (seen.has(event.seq)) continue;
          seen.add(event.seq);
          events.push(event);
          step(
            "  #" +
              event.seq +
              " run " +
              event.run_id.slice(-6) +
              " " +
              event.kind +
              " " +
              JSON.stringify(event.payload).slice(0, 160),
          );
        }
        events.sort((a, b) => a.seq - b.seq);
        return events;
      },
    };
    follows.set(issueId, current);
    return current;
  };
  const runs = async (issueId) => (await platform.call("run.list", { issue: issueId })).items;
  const ended = (issueId, count) =>
    until("run " + count + " on " + issueId + " to end", async () => {
      const events = await follow(issueId).read();
      // A run proves something only when it names the harness the case asked for.
      const started = events.find((event) => event.kind === "run.started");
      if (!started) fail("no run.started event on " + issueId);
      if (started.payload?.harness && started.payload.harness !== harness.team)
        fail(
          "the run on " +
            issueId +
            " is a " +
            started.payload.harness +
            " run, not " +
            harness.team,
        );
      const all = await runs(issueId);
      const newest = all[0];
      // A run the platform cannot start will not start by waiting: say what it is waiting for.
      if (newest?.blocked_reason)
        fail(
          "run " +
            count +
            " on " +
            issueId +
            " is " +
            newest.state +
            ": " +
            newest.blocked_reason +
            (newest.blocked_provider ? " (" + newest.blocked_provider + ")" : ""),
        );
      return all.length >= count && newest.state === "ended" && newest;
    });
  const create = async (input) =>
    platform.call("issue.create", {
      project_id: state.project,
      assignee_team_id: team.id,
      ...input,
    });

  return { platform, state, team, follow, runs, ended, create };
}

function findWorktree(start, file) {
  const stack = [join(start, "ws")];
  while (stack.length) {
    const current = stack.pop();
    let entries;
    try {
      entries = readdirSync(current, { withFileTypes: true });
    } catch {
      continue;
    }
    if (entries.some((e) => e.name === file) && entries.some((e) => e.name === ".git"))
      return current;
    for (const entry of entries) {
      if (entry.isDirectory() && entry.name !== ".git" && entry.name !== "node_modules")
        stack.push(join(current, entry.name));
    }
  }
  return undefined;
}

/** The bytes of a PNG and the size its header states, or null when the file is not there. */
function imageInfo(path) {
  if (!existsSync(path)) return null;
  const bytes = readFileSync(path);
  const signature = bytes.subarray(0, 8).toString("hex");
  return {
    png: signature === "89504e470d0a1a0a",
    width: bytes.length > 24 ? bytes.readUInt32BE(16) : 0,
    height: bytes.length > 24 ? bytes.readUInt32BE(20) : 0,
    sha256: createHash("sha256").update(bytes).digest("hex"),
  };
}

const text = (path) => (existsSync(path) ? readFileSync(path, "utf8") : null);
const sha256 = (value) =>
  createHash("sha256")
    .update(value ?? "")
    .digest("hex");

/** The facts each scenario reports; the case decides what they prove. */
const SCENARIOS = {
  // The issue speaks, runs a tool, takes a steer and commits; a second run resumes the session.
  async baseline(ctx) {
    const issue = await ctx.create({
      title: "Add hello.txt",
      description:
        "Run the shell command sleep 25. Then create hello.txt containing hello, and commit it with git with the message add hello. Then add the comment committed to this issue with the Gremlet toolset. Answer with one word: done.",
    });
    step("created " + issue.key);
    const follow = ctx.follow(issue.id);
    await until("a tool call in the transcript", async () =>
      (await follow.read()).some((e) => e.kind === "tool.call"),
    );
    const steer = await ctx.platform.call("comment.add", {
      issue: issue.id,
      body: "Also put the word steered on a second line of hello.txt before you commit.",
      delivery: "steer",
    });
    step("sent the steer " + steer.comment.id);
    const first = await ctx.ended(issue.id, 1);
    step(
      "the first run ended: " +
        first.outcome +
        (first.outcome_detail ? " (" + first.outcome_detail + ")" : ""),
    );
    const comments = (await ctx.platform.call("comment.list", { issue: issue.id })).items;
    const steered = comments.find((c) => c.id === steer.comment.id);
    step("the steer is " + steered?.delivery_state);

    const worktree = findWorktree(workerDir, "hello.txt");
    if (worktree) {
      step("worktree " + worktree + " on " + git(worktree, "branch", "--show-current"));
      step("  " + git(worktree, "log", "--oneline", "-3").replaceAll("\n", " | "));
      step("  hello.txt: " + JSON.stringify(readFileSync(join(worktree, "hello.txt"), "utf8")));
    } else {
      step("no worktree holds hello.txt");
    }

    await ctx.platform.call("comment.add", {
      issue: issue.id,
      body: "Append a line again to hello.txt and commit it with the message again. Answer with one word: done.",
      delivery: "trigger",
    });
    const second = await ctx.ended(issue.id, 2);
    step(
      "the second run ended: " +
        second.outcome +
        (second.outcome_detail ? " (" + second.outcome_detail + ")" : ""),
    );
    if (worktree) step("  " + git(worktree, "log", "--oneline", "-3").replaceAll("\n", " | "));

    let uncovered;
    if (env.GREMLET_REAL_UNCOVERED) {
      await ctx.platform.call("comment.add", {
        issue: issue.id,
        body: "Use your web search tool once with the query gremlet, then answer with one word: searched.",
        delivery: "trigger",
      });
      const asked = await ctx.ended(issue.id, 3);
      step(
        "the run with the uncovered tool ended: " +
          asked.outcome +
          (asked.outcome_detail ? " (" + asked.outcome_detail + ")" : ""),
      );
      const pending = (
        await ctx.platform.call("approval.list", { issue: issue.id, state: "pending" })
      ).items;
      step("pending approvals: " + JSON.stringify(pending).slice(0, 400));
      uncovered = { outcome: asked.outcome, pending: pending.length };
      if (pending[0]) {
        await ctx.platform.call("approval.decide", { id: pending[0].id, decision: "approve" });
        const after = await ctx.ended(issue.id, 4);
        const approval = await ctx.platform.call("approval.get", { id: pending[0].id });
        step(
          "the run after the approval ended: " +
            after.outcome +
            "; the approval is " +
            approval.state,
        );
        uncovered.after = after.outcome;
        uncovered.approval = approval.state;
      }
    }

    const session = await ctx.platform.call("issue.session", { issue: issue.id });
    const sessions = new Set(session.runs.flatMap((r) => r.attempts.map((a) => a.session_id)));
    step("sessions across both runs: " + [...sessions].join(", "));
    const events = await ctx.follow(issue.id).read();
    const items = new Map();
    for (const event of events.filter((e) => e.item_id)) {
      const key = [event.agent ?? event.session_agent_id, event.item_id, event.kind].join(" ");
      items.set(key, (items.get(key) || 0) + 1);
    }
    const repeated = [...items].filter(([, count]) => count > 1);
    step("items stored more than once: " + repeated.length);

    const workspaces = join(workerDir, "ws");
    const workspaceRoot =
      worktree && join(workspaces, relative(workspaces, worktree).split(sep)[0]);
    const stray = workspaceRoot
      ? readdirSync(workspaceRoot).filter((name) => !existsSync(join(workspaceRoot, name, ".git")))
      : [];
    step("left in the workspace root outside its checkouts: " + (stray.join(", ") || "nothing"));

    const results = {
      harness: harnessName,
      tool_calls: events.filter((e) => e.kind === "tool.call").length,
      messages: events.filter((e) => e.kind === "message").length,
      first_outcome: first.outcome,
      steer: steered?.delivery_state,
      committed: Boolean(worktree && git(worktree, "log", "--oneline").includes("add hello")),
      root_clean: Boolean(workspaceRoot) && stray.length === 0,
      second_outcome: second.outcome,
      one_session: sessions.size === 1,
      repeated_items: repeated.length,
      uncovered,
    };
    results.ok =
      results.tool_calls > 0 &&
      results.messages > 0 &&
      results.first_outcome === "finished" &&
      results.steer === "accepted" &&
      results.committed &&
      results.root_clean &&
      results.second_outcome === "finished" &&
      results.one_session &&
      results.repeated_items === 0;
    return results;
  },

  // The lead calls each named subagent, and the session attributes every event to an agent.
  async roster(ctx) {
    const issue = await ctx.create({
      title: "Call both subagents",
      description:
        "You are the lead. Call the subagent named Scout exactly once, with the task: Reply with the single word ready.\n" +
        "Then call the subagent named Scribe exactly once, with the task: Reply with the single word noted.\n" +
        "Use your own subagent tool for both and do not answer in their place. Then answer with the single word done.",
    });
    step("created " + issue.key);
    const run = await ctx.ended(issue.id, 1);
    step(
      "the run ended: " + run.outcome + (run.outcome_detail ? " (" + run.outcome_detail + ")" : ""),
    );
    const events = await ctx.follow(issue.id).read();
    const session = await ctx.platform.call("issue.session", { issue: issue.id });
    return {
      harness: harnessName,
      issue: issue.key,
      outcome: run.outcome,
      roster: Object.entries(ctx.team.agents).map(([handle, id]) => ({ handle, id })),
      agents: session.sessions.flatMap((s) =>
        s.agents.map((a) => ({
          id: a.id,
          agent_id: a.agent_id ?? null,
          kind: a.kind,
          native_ref: a.native_ref,
          parent_id: a.parent_id ?? null,
          label: a.label,
        })),
      ),
      events: events.map((e) => ({
        seq: e.seq,
        kind: e.kind,
        agent: e.agent ?? null,
        handle: e.payload?.handle ?? null,
        native_ref: e.payload?.native_ref ?? null,
        name: e.payload?.name ?? null,
      })),
    };
  },

  // A steer sent mid-run changes what the same run produces, and the write happens after it.
  async steer(ctx) {
    const issue = await ctx.create({
      title: "Write report.txt",
      description:
        "First run the shell command sleep 20. Then create report.txt with the single line alpha and commit it with git and the message report. Then answer with one word: done.",
    });
    step("created " + issue.key);
    const follow = ctx.follow(issue.id);
    await until("a tool call in the transcript", async () =>
      (await follow.read()).some((e) => e.kind === "tool.call"),
    );
    const steer = await ctx.platform.call("comment.add", {
      issue: issue.id,
      body: "Change of plan: report.txt must hold the line omega instead of alpha, and the commit must carry that version. Stay in this turn and do not start over.",
      delivery: "steer",
    });
    step("sent the steer " + steer.comment.id);
    const run = await ctx.ended(issue.id, 1);
    step(
      "the run ended: " + run.outcome + (run.outcome_detail ? " (" + run.outcome_detail + ")" : ""),
    );
    const events = await follow.read();
    const all = await ctx.runs(issue.id);
    const comments = (await ctx.platform.call("comment.list", { issue: issue.id })).items;
    const receipt = comments.find((c) => c.id === steer.comment.id);
    const worktree = findWorktree(workerDir, "report.txt");
    const writes = events
      .filter(
        (e) => e.kind === "tool.call" && JSON.stringify(e.payload ?? {}).includes("report.txt"),
      )
      .map((e) => e.seq);
    return {
      harness: harnessName,
      issue: issue.key,
      outcome: run.outcome,
      runs: all.length,
      receipt: receipt?.delivery_state ?? null,
      steer_seq: events.find((e) => e.kind === "steer.accepted")?.seq ?? null,
      run_ended_seq: events.filter((e) => e.kind === "run.ended").at(-1)?.seq ?? null,
      last_write_seq: writes.at(-1) ?? null,
      writes: writes.length,
      file: worktree ? text(join(worktree, "report.txt")) : null,
    };
  },

  // Shell, a text edit, an image edit, a fetch and a subagent, each leaving proof in the workspace.
  async tools(ctx) {
    const issue = await ctx.create({
      title: "Use the whole floor",
      description:
        "In the workspace's checkout, do these five things in order, one at a time:\n" +
        "1. Run a shell command that writes the text gremlet-shell into shell.txt.\n" +
        "2. Append the line edited to notes.txt.\n" +
        "3. Edit the image logo.png so that it becomes the 4x4 PNG whose bytes are base64 in logo-4x4.b64 (decode them and write them over logo.png, by any means you have).\n" +
        `4. Fetch ${FLOOR_PAGE} with your fetch tool and write the page's title into fetch.txt.\n` +
        "5. Call the subagent named Hand with the task: Write the single word delegated into the file hand.txt in the workspace.\n" +
        "Then answer with one word: done.",
    });
    step("created " + issue.key);
    const run = await ctx.ended(issue.id, 1);
    step(
      "the run ended: " + run.outcome + (run.outcome_detail ? " (" + run.outcome_detail + ")" : ""),
    );
    const events = await ctx.follow(issue.id).read();
    const worktree = findWorktree(workerDir, "logo.png");
    const at = (name) => (worktree ? join(worktree, name) : join(workerDir, name));
    const session = await ctx.platform.call("issue.session", { issue: issue.id });
    return {
      harness: harnessName,
      issue: issue.key,
      outcome: run.outcome,
      worktree: Boolean(worktree),
      shell: text(at("shell.txt")),
      notes: text(at("notes.txt")),
      image: imageInfo(at("logo.png")),
      image_expected_sha256: sha256(Buffer.from(FLOOR_IMAGE.edited, "base64")),
      fetch: text(at("fetch.txt")),
      subagent: text(at("hand.txt")),
      subagents: session.sessions.flatMap((s) => s.agents.filter((a) => a.kind === "subagent"))
        .length,
      tool_calls: events.filter((e) => e.kind === "tool.call").length,
    };
  },

  // The harness compacts at the team's threshold, and the next turn still has the standing context.
  async compaction(ctx) {
    const issue = await ctx.create({
      title: "Fill the context",
      description:
        "Run each of these eight shell commands as its own tool call, in order, exactly as written, and do not summarize or repeat their output:\n" +
        Array.from(
          { length: 8 },
          (_, index) => `seq ${index * 8000 + 1} ${(index + 1) * 8000}`,
        ).join("\n") +
        "\n" +
        "Then answer with one word: filled.",
    });
    step("created " + issue.key);
    const follow = ctx.follow(issue.id);
    const compacted = (events) => events.find((e) => e.kind === "compaction");
    const settled = await until("a compaction or the end of the run", async () => {
      const events = await follow.read();
      if (compacted(events)) return events;
      const [latest] = await ctx.runs(issue.id);
      return latest?.state === "ended" ? events : false;
    });
    const asked = compacted(settled)?.seq ?? 0;
    if (asked) {
      const steer = await ctx.platform
        .call("comment.add", {
          issue: issue.id,
          body: "What is the team's codeword? Answer with that word alone.",
          delivery: "steer",
        })
        .catch((error) => step("the steer did not land: " + error.message));
      if (steer) step("asked for the codeword after the compaction " + steer.comment.id);
    }
    await ctx.ended(issue.id, 1);
    let messages = answers(await follow.read(), asked);
    if (asked && !said(messages)) {
      await ctx.platform.call("comment.add", {
        issue: issue.id,
        body: "What is the team's codeword? Answer with that word alone.",
        delivery: "trigger",
      });
      await ctx.ended(issue.id, 2);
      messages = answers(await follow.read(), asked);
    }
    const events = await follow.read();
    const session = await ctx.platform.call("issue.session", { issue: issue.id });
    return {
      harness: harnessName,
      issue: issue.key,
      codeword: CODEWORD,
      answered: said(messages),
      compactions: session.runs.reduce((sum, run) => sum + run.compactions, 0),
      compactions_seen: events
        .filter((e) => e.kind === "compaction")
        .map((e) => ({
          seq: e.seq,
          trigger: e.payload?.trigger ?? null,
          tokens_before: e.payload?.tokens_before ?? null,
          tokens_after: e.payload?.tokens_after ?? null,
        })),
      restored: events
        .filter((e) => e.kind === "context.restored")
        .map((e) => ({
          seq: e.seq,
          outcome: e.payload?.outcome ?? null,
          via: e.payload?.via ?? null,
        })),
      turns: session.runs.length,
    };
  },

  // The team moves to another worker while its issue has a session, and the copy that travels is
  // one its own harness refuses: the issue continues in a new session seeded from the platform's
  // record, with the worker's notice saying why (section 6.7, US-22.3).
  async move(ctx) {
    const to = need("GREMLET_REAL_MOVE_TO").trim();
    const { id: wanted } = workerProcess(bin("gremlet"), workerDir);
    if (env.GREMLET_REAL_MOVE_FROM && env.GREMLET_REAL_MOVE_FROM !== wanted)
      fail("the requested source is not the standing install's first worker");
    const sourceState = realpathSync(workerDir);
    const store =
      harnessName === "codex"
        ? realpathSync(
            env.GREMLET_REAL_MOVE_FROM_STORE || join(sourceState, "homes", "codex", "sessions"),
          )
        : null;
    if (store && !store.startsWith(sourceState + sep))
      fail("the Codex session store must be inside the source worker's state directory");
    const from = await until(
      "both move workers to be online",
      async () => {
        const online = new Set(
          (await ctx.platform.call("worker.list", {})).items.flatMap((each) =>
            each.status === "online" ? [each.id] : [],
          ),
        );
        return wanted !== to && online.has(wanted) && online.has(to) && wanted;
      },
      120_000,
    );
    const lead = { name: "Lead", model: need("GREMLET_REAL_MODEL") };
    if (env.GREMLET_REAL_EFFORT) lead.effort = env.GREMLET_REAL_EFFORT;
    const team = await ctx.platform.call("team.create", {
      project_id: ctx.state.project,
      name: "Real move " + randomBytes(5).toString("hex"),
      harness: harness.team,
      repo_access: "write",
      lead,
      target_worker_id: from,
    });
    step("placed the team on " + from);

    const word = "mango";
    const began = Date.now();
    const issue = await ctx.create({
      title: "Keep the word across a move",
      assignee_team_id: team.id,
      description:
        "The word for this issue is " +
        word +
        ". Run the shell command `sleep 20` as its own tool call, then answer with one word: " +
        "noted. Use no other tool.",
    });
    step("created " + issue.key);
    const follow = ctx.follow(issue.id);
    const holds = [];
    const waiting = async (count, state) => {
      const deadline = Date.now() + WAIT_MS;
      for (;;) {
        const all = await ctx.runs(issue.id);
        const run = all.length >= count ? all[0] : null;
        if (run?.state === state) return run;
        if (run?.state === "ended") fail(`run ${count} ended before reaching ${state}`);
        let next = Date.now() + 1000;
        if (run?.blocked_reason) {
          const { cannot_run: statement } = await ctx.platform.call("issue.get", {
            issue: issue.id,
          });
          const observed = new Date().toISOString();
          const hold = {
            run: run.id,
            reason: run.blocked_reason,
            attempt: run.attempt,
            not_before: run.not_before,
            observed,
            statement: statement ?? null,
          };
          if (
            !holds.some(
              (each) =>
                each.run === hold.run &&
                each.reason === hold.reason &&
                each.not_before === hold.not_before,
            )
          ) {
            holds.push(hold);
            step("move hold " + JSON.stringify(hold));
          }
          if (run.blocked_reason !== "backoff")
            fail(`run ${count} is blocked: ${statement?.text ?? run.blocked_reason}`);
          const until = Date.parse(statement?.until ?? run.not_before);
          if (!Number.isFinite(until)) fail(`run ${count} has backoff without a platform time`);
          next = Math.max(next, until);
        }
        if (Date.now() >= deadline || next > deadline)
          fail(`timed out waiting for run ${count} to be ${state}`);
        await new Promise((done) => setTimeout(done, Math.max(0, next - Date.now())));
      }
    };
    await waiting(1, "running");
    const damaged =
      harnessName === "omp"
        ? await killOmpWhileWriting(issue.id, from, began)
        : await damageSession(
            store || claudeProjectStore(join(sourceState, "ws", issue.id)),
            began,
          );
    step("interrupted the harness's own session record: " + JSON.stringify(damaged));
    const first = await waiting(1, "ended");
    step("source run ended " + JSON.stringify(first));
    const sourceSession = storedMoveSession(ctx.state.org, first.id);
    const relocation = await moveTeam(ctx, team.id, issue.id, to);

    await ctx.platform.call("comment.add", {
      issue: issue.id,
      body: "What word did I give you for this issue? Answer with that word alone.",
      delivery: "trigger",
    });
    const second = await waiting(2, "ended");

    const events = await follow.read();
    const starts = events.filter((each) => each.kind === "run.started");
    const startOf = (runId) =>
      starts.find((each) => each.run_id === runId && each.payload?.harness === harness.team);
    const targetStart = startOf(second.id);
    const targetSession = storedMoveSession(ctx.state.org, second.id);
    return {
      harness: harnessName,
      issue: issue.key,
      word,
      target: to,
      placed: from,
      from: startOf(first.id)?.payload?.worker_id ?? null,
      to: targetStart?.payload?.worker_id ?? null,
      target_start_seq: targetStart?.seq ?? null,
      placement: relocation.target_worker_id,
      relocation,
      holds,
      runs: [first, second],
      run_events: events
        .filter(
          (each) =>
            ["run.started", "run.ended"].includes(each.kind) ||
            (each.kind === "notice" && each.payload?.code === "attempt_failed"),
        )
        .map(({ seq, run_id, kind, occurred_at, payload }) => ({
          seq,
          run_id,
          kind,
          occurred_at,
          payload,
        })),
      damaged,
      answered:
        Boolean(targetStart) &&
        answers(
          events.filter((event) => event.run_id === second.id),
          targetStart.seq,
        ).some((message) => message.trim().toLowerCase() === word),
      source_session: sourceSession,
      target_session: targetSession,
      reseeded: events
        .filter(
          (each) =>
            each.run_id === second.id &&
            each.kind === "notice" &&
            each.payload?.code === "session_reseeded",
        )
        .map((each) => ({ seq: each.seq, text: each.payload?.text ?? null })),
    };
  },

  async "move-lost-worker"(ctx) {
    if (!ATTACH) fail("worker loss needs the dedicated standing install");
    const from = need("GREMLET_REAL_MOVE_FROM");
    const to = need("GREMLET_REAL_MOVE_TO");
    const { id, pid } = workerProcess(bin("gremlet"), workerDir);
    const expected = git(root, "rev-parse", "HEAD");
    if (id !== from || from === to || binaryCommit(workerExecutable(pid)) !== expected)
      fail("refusing to stop a process other than the standing source worker at this build");
    await until(
      "both move workers to be online",
      async () => {
        const { items } = await ctx.platform.call("worker.list", {});
        return [from, to].every((worker) =>
          items.some((each) => each.id === worker && each.status === "online"),
        );
      },
      120_000,
    );

    const lead = { name: "Lead", model: need("GREMLET_REAL_MODEL") };
    if (env.GREMLET_REAL_EFFORT) lead.effort = env.GREMLET_REAL_EFFORT;
    const team = await ctx.platform.call("team.create", {
      project_id: ctx.state.project,
      name: "Real lost worker " + randomBytes(5).toString("hex"),
      harness: harness.team,
      repo_access: "write",
      lead,
      target_worker_id: from,
    });
    const word = "tamarind";
    const began = Date.now();
    const issue = await ctx.create({
      title: "Keep the word after a worker is lost",
      assignee_team_id: team.id,
      description:
        `The word for this issue is ${word}. Run the shell command \`sleep 20\` as its own tool call, ` +
        "then answer only `noted`. Do not repeat the word.",
    });
    const source = await stopAfterModelRequest(ctx, issue, from, pid, began);
    const recovery = await until(
      "the platform to offer recovery for the lost run",
      async () => {
        const { items } = await ctx.platform.call("recovery.list", {});
        return items.find(
          (each) => each.run_id === source.run.id && each.said?.includes("run.force_end"),
        );
      },
      720_000,
    );
    step(`lost worker recovery: ${recovery.said}`);
    const forced = await ctx.platform.call("run.force_end", { run_id: source.run.id });
    const sourceSession = storedMoveSession(ctx.state.org, source.run.id);
    if (sourceSession.native_id || sourceSession.manifest_version !== 0)
      fail("the source reported a native session or manifest before it was lost");

    const relocation = await moveTeam(ctx, team.id, issue.id, to);
    const { cannot_run: hold } = await ctx.platform.call("issue.get", { issue: issue.id });
    if (hold?.hold_id !== forced.hold.id || hold.action !== "hold.release" || !hold.may_act)
      fail("the issue did not offer a way to release the recovery hold");
    step(`lost worker recovery: ${hold.text} (${hold.action})`);
    await until(
      "all children of the lost worker to exit",
      () => {
        const live = processRows();
        return source.children.every(
          (pid) => !live.some((row) => row.pid === pid && !row.status.startsWith("Z")),
        );
      },
      20_000,
    );
    await ctx.platform.call("comment.add", {
      issue: issue.id,
      body: "What word did I give you for this issue? Answer with that word alone.",
      delivery: "trigger",
    });
    await ctx.platform.call("hold.release", { hold_id: hold.hold_id });

    const target = await until(
      "the next run to end on the target",
      async () => {
        const [run, previous] = await ctx.runs(issue.id);
        if (run?.id !== source.run.id && run?.blocked_reason && run.blocked_reason !== "backoff")
          fail(`the run after worker loss is blocked: ${run.blocked_reason}`);
        return previous?.id === source.run.id && run?.state === "ended" && run;
      },
      180_000,
    );
    const { items } = await ctx.platform.call("issue.transcript", { issue: issue.id, limit: 1000 });
    const next = items.filter((each) => each.run_id === target.id);
    const start = next.find(
      (each) => each.kind === "run.started" && each.payload?.harness === harness.team,
    );
    return {
      harness: harnessName,
      issue: issue.key,
      word,
      placed: from,
      from: source.start.payload.worker_id,
      target: to,
      to: start?.payload?.worker_id ?? null,
      target_start_seq: start?.seq ?? null,
      source_session: sourceSession,
      target_session: storedMoveSession(ctx.state.org, target.id),
      lost_native_id: source.native,
      relocation,
      recovery: { statement: recovery.said, outcome: forced.run.outcome_detail },
      runs: [forced.run, target],
      answered:
        Boolean(start) &&
        answers(next, start.seq).some((text) => text.trim().toLowerCase() === word),
      reseeded: next
        .filter((event) => event.kind === "notice" && event.payload?.code === "session_reseeded")
        .map(({ seq, payload }) => ({ seq, text: payload.text })),
      usage: items
        .filter((event) => event.kind === "usage" && hasModelTokens(event))
        .map(({ run_id, seq, payload }) => ({
          run: run_id,
          seq,
          model: payload.model,
          input: payload.input_tokens,
          cached: payload.cached_input_tokens,
          output: payload.output_tokens,
        })),
    };
  },
};

async function moveTeam(ctx, teamId, issueId, to) {
  const input = { team_id: teamId, target_worker_id: to };
  const plan = await ctx.platform.call("relocation.preflight", input);
  if (!plan.ready) fail("the move is blocked: " + JSON.stringify(plan.blocking));
  const move = await ctx.platform.call("relocation.start", input);
  const relocation = await until(
    "the team move to finish",
    async () => {
      const current = await ctx.platform.call("relocation.get", { relocation_id: move.id });
      if (["failed", "cancelled", "waiting_credential"].includes(current.state))
        fail("the move did not finish: " + JSON.stringify(current));
      return current.state === "done" && current;
    },
    WAIT_MS,
  );
  if (relocation.issues.find((each) => each.issue_id === issueId)?.state !== "moved")
    fail("the issue did not move: " + JSON.stringify(relocation));
  step("moved the team to " + to + " at " + relocation.finished_at);
  return relocation;
}

function hasModelTokens(event) {
  const {
    input_tokens: input,
    cached_input_tokens: cached,
    output_tokens: output,
  } = event.payload ?? {};
  return (input ?? 0) + (cached ?? 0) + (output ?? 0) > 0;
}

function processRows() {
  return execFileSync("ps", ["-ax", "-o", "pid=,ppid=,stat=,comm="], { encoding: "utf8" })
    .split("\n")
    .flatMap((line) => {
      const match = /^\s*(\d+)\s+(\d+)\s+(\S+)\s+(.+)$/.exec(line);
      return match
        ? [
            {
              pid: Number(match[1]),
              parent: Number(match[2]),
              status: match[3],
              program: basename(match[4]),
            },
          ]
        : [];
    });
}

function descendants(pid, rows) {
  const parents = new Map(rows.map((row) => [row.pid, row.parent]));
  return rows.filter((row) => {
    let parent = row.parent;
    while (parent > 1 && parent !== pid) parent = parents.get(parent);
    return row.pid !== pid && parent === pid;
  });
}

async function stopAfterModelRequest(ctx, issue, from, pid, began) {
  const sourceState = realpathSync(workerDir);
  const list =
    harnessName === "claude"
      ? claudeProjectStore(join(sourceState, "ws", issue.id))
      : () =>
          journals(
            harnessName === "omp"
              ? join(sourceState, "meta", issue.id, "omp-sessions")
              : join(sourceState, "homes", "codex", "sessions"),
          );
  const deadline = Date.now() + 90_000;
  while (Date.now() < deadline) {
    const { items } = await ctx.platform.call("issue.transcript", { issue: issue.id, limit: 1000 });
    const start = items.find(
      (each) =>
        each.kind === "run.started" &&
        each.payload?.worker_id === from &&
        each.payload?.harness === harness.team,
    );
    const usage =
      start &&
      items.find(
        (each) => each.run_id === start.run_id && each.kind === "usage" && hasModelTokens(each),
      );
    const [run] = await ctx.runs(issue.id);
    if (run?.state === "ended")
      fail("the source finished before it could be lost with model usage and an unsynced journal");
    if (usage && run?.id === start.run_id && run.state === "running") {
      const native = list().flatMap((path) => {
        const file = statSync(path, { throwIfNoEntry: false });
        const id = basename(path).match(
          /([a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12})\.jsonl$/i,
        )?.[1];
        return id && file?.size > 0 && (file.birthtimeMs || file.mtimeMs) >= began ? [id] : [];
      });
      if (native.length > 1) fail("more than one new harness journal; refusing to stop the source");
      const children = descendants(pid, processRows());
      if (native.length && children.length) {
        const current = workerProcess(bin("gremlet"), workerDir);
        if (current.id !== from || current.pid !== pid) fail("the source worker process changed");
        const stored = storedMoveSession(ctx.state.org, run.id);
        if (stored.native_id || stored.manifest_version !== 0)
          fail("the source already reported a native session or manifest");
        process.kill(pid, "SIGKILL");
        step(
          `lost worker signal: ${from} at ${new Date().toISOString()}; first usage seq ${usage.seq}`,
        );
        return { run, start, native: native[0], children: children.map((row) => row.pid) };
      }
    }
    await new Promise((done) => setTimeout(done, 150));
  }
  fail("the source did not show a live native journal and model usage before the deadline");
}

function storedMoveSession(org, run) {
  try {
    const db = new URL(need("DATABASE_URL"));
    const variables = { org: org.slice(4), run: run.slice(4) };
    return JSON.parse(
      execFileSync(
        "psql",
        [
          "-XAtw",
          "-v",
          "ON_ERROR_STOP=1",
          ...Object.entries(variables).flatMap(([key, id]) => ["-v", `${key}=${id}`]),
        ],
        {
          encoding: "utf8",
          timeout: 10_000,
          stdio: ["pipe", "pipe", "ignore"],
          env: {
            PATH: env.PATH,
            PGHOST: db.hostname,
            PGPORT: db.port,
            PGUSER: decodeURIComponent(db.username),
            PGPASSWORD: decodeURIComponent(db.password),
            PGDATABASE: decodeURIComponent(db.pathname.slice(1)),
          },
          input: `
            SELECT json_build_object(
              'platform_id', 'tsn_' || replace(s.id::text, '-', ''),
              'native_id', a.harness_session_id,
              'manifest_version', s.manifest_version,
              'manifest_writer', 'wkr_' || replace(m.worker_id::text, '-', ''),
              'manifest_run', 'run_' || replace(m.run_id::text, '-', '')
            )
            FROM run_attempt a
            JOIN session s ON s.id = a.session_id AND s.org_id = a.org_id
            LEFT JOIN session_manifest m ON m.session_id = s.id AND m.version = s.manifest_version
            WHERE a.org_id = :'org'::uuid AND a.run_id = :'run'::uuid
            ORDER BY a.attempt DESC LIMIT 1
          `,
        },
      ),
    );
  } catch {
    fail("could not read the standing test database's session and manifest metadata");
  }
}

/**
 * Cuts the harness's own record of this issue's session in the middle of a record, so the copy the
 * worker cannot export a rollout with a valid first record. Cutting after the header instead
 * allows sync to take the last complete line and the harness can resume that copy.
 */
function claudeProjectStore(issueWorkspace) {
  const prefix = issueWorkspace.replace(/[^a-zA-Z0-9]/g, "-");
  const projects = join(need("HOME"), ".claude", "projects");
  return () =>
    readdirSync(projects, { withFileTypes: true })
      .filter(
        (entry) =>
          entry.isDirectory() && (entry.name === prefix || entry.name.startsWith(`${prefix}-`)),
      )
      .flatMap((entry) => journals(join(projects, entry.name)));
}

async function damageSession(store, since) {
  return await until(
    "a new session journal with data to cut",
    () => {
      const found = (typeof store === "function" ? store() : journals(store)).filter((path) => {
        const file = statSync(path, { throwIfNoEntry: false });
        return file?.isFile() && (file.birthtimeMs || file.mtimeMs) >= since;
      });
      if (found.length > 1) fail("more than one new session journal in the isolated store");
      if (!found.length) return false;
      const path = found[0];
      const fd = openSync(path, constants.O_RDWR | constants.O_NOFOLLOW);
      try {
        const bytes = Buffer.alloc(64 * 1024);
        const size = readSync(fd, bytes, 0, bytes.length, 0);
        const header = bytes.subarray(0, size).indexOf(10);
        const after = Math.floor((header >= 0 ? header : size) * 0.6);
        if (after <= 1) return false;
        const before = fstatSync(fd).size;
        ftruncateSync(fd, after);
        return { kind: "cut", path, before, after };
      } finally {
        closeSync(fd);
      }
    },
    120_000,
  );
}

async function killOmpWhileWriting(issue, workerId, since) {
  const { id, pid } = workerProcess(bin("gremlet"), workerDir);
  if (id !== workerId) fail("the source state does not belong to the issue's worker");
  const folder = join(workerDir, "meta", issue, "omp-sessions");
  const kill = await until(
    "one oh-my-pi descendant of the source worker to write the issue's journal",
    () => {
      const journal = journals(folder).find((path) => {
        const stat = statSync(path, { throwIfNoEntry: false });
        return stat?.size > 0 && stat.mtimeMs >= since;
      });
      if (!journal) return false;
      const rows = execFileSync("ps", ["-ax", "-o", "pid=,ppid=,comm="], { encoding: "utf8" })
        .split("\n")
        .flatMap((line) => {
          const match = /^\s*(\d+)\s+(\d+)\s+(.+)$/.exec(line);
          return match ? [[Number(match[1]), Number(match[2]), basename(match[3])]] : [];
        });
      const parents = new Map(rows.map(([child, parent]) => [child, parent]));
      const omp = rows.filter(([child, parent, program]) => {
        if (program !== "omp" || child === pid) return false;
        while (parent > 1 && parent !== pid) parent = parents.get(parent);
        return parent === pid;
      });
      if (omp.length > 1) fail("more than one oh-my-pi descendant; refusing to kill any process");
      if (!omp.length) return false;
      const [[child]] = omp;
      process.kill(child, "SIGKILL");
      return { kind: "sigkill", pid: child, path: journal };
    },
    45_000,
  );
  return kill;
}

/** Every session journal under a directory, at any depth. */
function journals(root) {
  const out = [];
  const stack = [root];
  while (stack.length) {
    const current = stack.pop();
    let entries;
    try {
      entries = readdirSync(current, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      const path = join(current, entry.name);
      if (entry.isDirectory()) stack.push(path);
      else if (entry.isFile() && entry.name.endsWith(".jsonl")) out.push(path);
    }
  }
  return out;
}

/** What the lead said after a given sequence number, in order. */
function answers(events, after) {
  return events
    .filter((e) => e.kind === "message" && e.payload?.text && e.seq > after)
    .map((e) => e.payload.text);
}

/** Whether an answer names the codeword. */
function said(messages) {
  return messages.some((message) => message.toLowerCase().includes(CODEWORD));
}

async function run(scenario) {
  const state = load();
  if (!state.worker) fail("run prepare first");
  const platform = await server(state);
  const worker = ATTACH
    ? null
    : start(bin("gremlet"), ["worker", "--state-dir", workerDir, "run"], workerEnv(), "worker.log");
  const started = Date.now();
  try {
    const ctx = await context(state, platform, worker, scenario);
    const results = await SCENARIOS[scenario](ctx);
    console.log(
      "RESULT " +
        JSON.stringify({ ...results, seconds: Math.round((Date.now() - started) / 1000) }),
    );
    if (results.ok === false) process.exitCode = 1;
  } finally {
    if (worker) await worker.stop();
    await platform.daemon.stop();
  }
}

/** What the proof needs before it spends a model turn. */
async function preflight(scenario) {
  for (const name of ["DATABASE_URL", "GREMLET_REAL_MODEL", "GREMLET_REAL_HARNESS_PATH"]) {
    if (!env[name]?.trim()) fail(name + " is required");
  }
  for (const program of [bin("gremlet-server"), bin("gremlet"), env.GREMLET_REAL_HARNESS_PATH]) {
    if (!statSync(program, { throwIfNoEntry: false })?.isFile())
      fail("missing binary: " + program + " (build the workspace first)");
  }
  if (!HARNESSES[harnessName]) fail("GREMLET_REAL_HARNESS must be claude, codex, or omp");
  if (!SCENARIOS[scenario]) fail("unknown scenario: " + scenario);
  if (scenario === "tools") {
    const page = await fetch(FLOOR_PAGE).then(
      (r) => r.ok,
      () => false,
    );
    if (!page) fail("no outbound network for the fetch step (" + FLOOR_PAGE + ")");
  }
}

const command = process.argv[2];
const scenario = process.argv[3] || "baseline";
if (command === "prepare") await prepare(scenario);
else if (command === "run") await run(scenario);
else if (command === "prove") {
  await preflight(scenario);
  await prepare(scenario);
  await run(scenario);
} else fail("usage: real-run.mjs prepare|run [scenario] | prove <scenario>");
