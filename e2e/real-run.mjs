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
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  symlinkSync,
  truncateSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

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
    const store = need("GREMLET_REAL_MOVE_FROM_STORE").trim();
    // Run one has to happen somewhere else: the team's placement names that worker first, so the
    // move is a change and not a run that had already landed on the target.
    const wanted = env.GREMLET_REAL_MOVE_FROM?.trim();
    const from = await until(
      "a worker other than the target to be online",
      async () => {
        const online = (await ctx.platform.call("worker.list", {})).items.filter(
          (each) => each.status === "online" && each.id !== to,
        );
        return (wanted ? online.find((each) => each.id === wanted) : online[0])?.id ?? false;
      },
      120_000,
    );
    await ctx.platform.call("team.update", { team_id: ctx.team.id, target_worker_id: from });
    step("placed the team on " + from);

    const word = "mango";
    const issue = await ctx.create({
      title: "Keep the word across a move",
      description:
        "The word for this issue is " +
        word +
        ". Run the shell command `sleep 20` as its own tool call, then answer with one word: " +
        "noted. Use no other tool.",
    });
    step("created " + issue.key);
    const follow = ctx.follow(issue.id);
    // The platform queues a run before it starts it and backs off after the one before it, so each
    // run is read by its own state rather than by the number of run.started events.
    const waiting = (count, state) =>
      until(
        "run " + count + " to be " + state,
        async () => {
          const all = await ctx.runs(issue.id);
          return all.length >= count && all[0].state === state;
        },
        300_000,
      );
    const began = Date.now();
    // The session copy has to be one the harness cannot resume when it arrives on the target, so
    // the harness's own record of this session is cut in the middle of a record. By default the
    // cut is made once the first run has ended and the harness has exited, which is the copy a
    // move carries at its checkpoint; GREMLET_REAL_MOVE_CUT=during cuts it while the run is still
    // writing, for a harness whose copy is uploaded at the end of the run instead.
    const when = env.GREMLET_REAL_MOVE_CUT === "during" ? "during" : "after";
    if (when === "during") await waiting(1, "running");
    else await waiting(1, "ended");
    const damaged = await damageSession(store, began);
    step("cut the harness's own session record at " + damaged.after + " of " + damaged.before);
    if (when === "during") await waiting(1, "ended");

    const before = await ctx.platform.call("issue.session", { issue: issue.id });
    const sessionsBefore = before.sessions
      .filter((each) => each.team_id === ctx.team.id)
      .map((each) => each.id);
    const team = await ctx.platform.call("team.update", {
      team_id: ctx.team.id,
      target_worker_id: to,
    });
    step("moved the team to " + to);

    await ctx.platform.call("comment.add", {
      issue: issue.id,
      body: "What word did I give you for this issue? Answer with that word alone.",
      delivery: "trigger",
    });
    await waiting(2, "ended");

    const events = await follow.read();
    const after = await ctx.platform.call("issue.session", { issue: issue.id });
    const starts = events.filter((each) => each.kind === "run.started");
    const runs = await ctx.runs(issue.id);
    // Oldest first: the run before the move, then the one after it.
    const first = runs.at(-1);
    const second = runs[0];
    const workerOf = (runId) =>
      starts.find((each) => each.run_id === runId)?.payload?.worker_id ?? null;
    const answersAfter = starts.find((each) => each.run_id === second?.id)?.seq ?? 0;
    return {
      harness: harnessName,
      issue: issue.key,
      word,
      target: to,
      placed: from,
      from: workerOf(first?.id),
      to: workerOf(second?.id),
      placement: team?.team?.target_worker_id ?? null,
      damaged,
      cut: when,
      answered: answers(events, answersAfter).some((message) =>
        message.toLowerCase().includes(word),
      ),
      sessions_before: sessionsBefore,
      sessions_after: after.sessions
        .filter((each) => each.team_id === ctx.team.id)
        .map((each) => ({ id: each.id, state: each.state })),
      reseeded: events
        .filter((each) => each.kind === "notice" && each.payload?.code === "session_reseeded")
        .map((each) => ({ seq: each.seq, text: each.payload?.text ?? null })),
      turns: after.runs.length,
    };
  },
};

/**
 * Cuts the harness's own record of this issue's session in the middle of a record, so the copy the
 * worker uploads at the end of the run is one the harness itself will refuse to resume. Nothing in
 * the product changes: the file belongs to the harness, and only this run's own file is touched —
 * the newest one written since the run started.
 */
async function damageSession(store, since) {
  const file = await until(
    "the harness's own session file",
    () => {
      const found = journals(store).filter(
        (path) =>
          statSync(path).mtimeMs >= since - 10_000 &&
          // The harness's own session store, not the worker's record of the run beside it.
          (/\/sessions\//.test(path) || /\/omp-sessions\//.test(path)),
      );
      return found.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0] ?? false;
    },
    120_000,
  );
  const before = statSync(file).size;
  // Not at a line boundary: the record the cut lands in is left half-written.
  const after = Math.max(1, Math.floor(before * 0.6));
  truncateSync(file, after);
  return { path: file, before, after };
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
      else if (entry.name.endsWith(".jsonl")) out.push(path);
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
