#!/usr/bin/env node
// One real run end to end on this machine: a local platform, a CLI worker paired as the member's own,
// a team on a real harness, an issue whose run speaks, runs tools, takes a steer and commits on
// the issue's branch without leaving anything in the workspace root outside its checkout, and a
// second run that resumes the session. It spends model turns on the
// harness's own login, so it never runs in CI.
//
//   node e2e/real-run.mjs prepare   creates the instance once and acknowledges the login notice
//   node e2e/real-run.mjs run       runs the issue and checks every step
//
// Environment: GREMLET_REAL_DIR (the instance directory, kept between calls), DATABASE_URL (a
// database only this instance uses), GREMLET_REAL_HARNESS (claude, codex, or omp),
// GREMLET_REAL_HARNESS_PATH (the pinned binary), GREMLET_REAL_MODEL (for omp, a model of the
// login's provider, such as openai-codex/gpt-6-luna), GREMLET_REAL_EFFORT (optional), and
// GREMLET_REAL_UNCOVERED (optional: a third run asks for a tool no worker rule covers, its
// approval is granted, and the run after it uses the tool once). The worker runs as this user
// with this HOME, so the run uses the harness's own login at its standard location: sign in to
// the harness there first.

import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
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
  omp: { team: "oh_my_pi", provider: "openai-codex", key: "OPENAI_API_KEY", program: "omp" },
};
const WAIT_MS = Number(env.GREMLET_REAL_WAIT_MS || 600_000);
const routes = new Map(
  Object.entries(JSON.parse(readFileSync(join(root, "api/openapi.json"), "utf8")).paths).flatMap(
    ([path, methods]) =>
      Object.entries(methods).map(([method, operation]) => [operation.operationId, [method, path]]),
  ),
);

function fail(message) {
  console.error("FAIL " + message);
  process.exit(1);
}

function step(message) {
  console.log(new Date().toISOString().slice(11, 19) + " " + message);
}

const dir = resolve(need("GREMLET_REAL_DIR"));
const harnessName = need("GREMLET_REAL_HARNESS");
const harness =
  HARNESSES[harnessName] || fail("GREMLET_REAL_HARNESS must be claude, codex, or omp");
const statePath = join(dir, "instance.json");
const workerDir = join(dir, "worker");
const load = () => (existsSync(statePath) ? JSON.parse(readFileSync(statePath, "utf8")) : {});
const save = (state) => writeFileSync(statePath, JSON.stringify(state, null, 2), { mode: 0o600 });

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

async function prepare() {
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
      git(seed, "add", "README.md");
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
    if (!state.teams[harnessName]) {
      const lead = { name: "Lead", model: need("GREMLET_REAL_MODEL") };
      if (env.GREMLET_REAL_EFFORT) lead.effort = env.GREMLET_REAL_EFFORT;
      const team = await platform.call("team.create", {
        project_id: state.project,
        name: "Real " + harnessName,
        harness: harness.team,
        repo_access: "write",
        lead,
      });
      state.teams[harnessName] = team.id;
      save(state);
      step("created the team " + team.id);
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
    if (!state.login) {
      const workers = await platform.call("worker.list", {});
      const workerId = workers.items[0]?.id || fail("the paired worker is not listed");
      const provider = harness.team === "oh_my_pi" ? { provider: harness.provider } : {};
      const notice = await platform.call("worker_login.notice", {
        worker_id: workerId,
        harness: harness.team,
        ...provider,
      });
      await platform.call("worker_login.acknowledge", {
        worker_id: workerId,
        harness: harness.team,
        ...provider,
        notice_version: notice.version,
        ...(notice.confirmation ? { confirmation: notice.confirmation } : {}),
      });
      state.login = { worker: workerId };
      save(state);
      step("acknowledged the " + harness.team + " login notice on worker " + workerId);
    }
  } finally {
    await platform.daemon.stop();
  }
}

async function run() {
  const state = load();
  if (!state.worker) fail("run prepare first");
  const platform = await server(state);
  const worker = start(
    bin("gremlet"),
    ["worker", "--state-dir", workerDir, "run"],
    workerEnv(),
    "worker.log",
  );
  const started = Date.now();
  try {
    const teamId = state.teams[harnessName];
    await until(
      "the worker to be online with its " + harness.team + " login signed in",
      async () => {
        if (worker.status !== undefined) fail("the worker exited: " + worker.out.slice(-2000));
        const workers = await platform.call("worker.list", {});
        if (!workers.items.some((w) => w.status === "online")) return false;
        const logins = await platform.call("worker_login.list", {});
        return logins.items.some((l) => l.harness === harness.team && l.state === "signed_in");
      },
      120_000,
    );
    step("the worker is online");

    const issue = await platform.call("issue.create", {
      project_id: state.project,
      assignee_team_id: teamId,
      title: "Add hello.txt",
      description:
        "Run the shell command sleep 25. Then create hello.txt containing hello, and commit it with git with the message add hello. Then add the comment committed to this issue with the Gremlet toolset. Answer with one word: done.",
    });
    step("created " + issue.key);
    const seen = new Set();
    const transcript = async () => {
      const page = await platform.call("issue.transcript", { issue: issue.id, limit: 1000 });
      for (const event of page.items) {
        if (seen.has(event.seq)) continue;
        seen.add(event.seq);
        const text = JSON.stringify(event.payload).slice(0, 160);
        step("  #" + event.seq + " run " + event.run_id.slice(-6) + " " + event.kind + " " + text);
      }
      return page.items;
    };
    const runs = async () => (await platform.call("run.list", { issue: issue.id })).items;

    await until("a tool call in the transcript", async () =>
      (await transcript()).some((e) => e.kind === "tool.call"),
    );
    const steer = await platform.call("comment.add", {
      issue: issue.id,
      body: "Also put the word steered on a second line of hello.txt before you commit.",
      delivery: "steer",
    });
    step("sent the steer " + steer.comment.id);
    const first = await until("the first run to end", async () => {
      await transcript();
      const [latest] = await runs();
      return latest?.state === "ended" && latest;
    });
    step(
      "the first run ended: " +
        first.outcome +
        (first.outcome_detail ? " (" + first.outcome_detail + ")" : ""),
    );
    const comments = (await platform.call("comment.list", { issue: issue.id })).items;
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

    await platform.call("comment.add", {
      issue: issue.id,
      body: "Append a line again to hello.txt and commit it with the message again. Answer with one word: done.",
      delivery: "trigger",
    });
    const second = await until("the second run to end", async () => {
      await transcript();
      const all = await runs();
      return all.length >= 2 && all[0].state === "ended" && all[0];
    });
    step(
      "the second run ended: " +
        second.outcome +
        (second.outcome_detail ? " (" + second.outcome_detail + ")" : ""),
    );
    if (worktree) step("  " + git(worktree, "log", "--oneline", "-3").replaceAll("\n", " | "));

    let uncovered;
    if (env.GREMLET_REAL_UNCOVERED) {
      await platform.call("comment.add", {
        issue: issue.id,
        body: "Use your web search tool once with the query gremlet, then answer with one word: searched.",
        delivery: "trigger",
      });
      const ended = (count) => async () => {
        await transcript();
        const all = await runs();
        return all.length >= count && all[0].state === "ended" && all[0];
      };
      const asked = await until("the run with the uncovered tool to end", ended(3));
      step(
        "the run with the uncovered tool ended: " +
          asked.outcome +
          (asked.outcome_detail ? " (" + asked.outcome_detail + ")" : ""),
      );
      const pending = (await platform.call("approval.list", { issue: issue.id, state: "pending" }))
        .items;
      step("pending approvals: " + JSON.stringify(pending).slice(0, 400));
      uncovered = { outcome: asked.outcome, pending: pending.length };
      if (pending[0]) {
        await platform.call("approval.decide", { id: pending[0].id, decision: "approve" });
        const after = await until("the run after the approval to end", ended(4));
        const approval = await platform.call("approval.get", { id: pending[0].id });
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

    const session = await platform.call("issue.session", { issue: issue.id });
    const sessions = new Set(session.runs.flatMap((r) => r.attempts.map((a) => a.session_id)));
    step("sessions across both runs: " + [...sessions].join(", "));
    const events = await transcript();
    const items = new Map();
    for (const event of events.filter((e) => e.item_id)) {
      const key = [event.agent_id ?? event.session_agent_id, event.item_id, event.kind].join(" ");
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
      seconds: Math.round((Date.now() - started) / 1000),
    };
    console.log("RESULT " + JSON.stringify(results));
    const ok =
      results.tool_calls > 0 &&
      results.messages > 0 &&
      results.first_outcome === "finished" &&
      results.steer === "accepted" &&
      results.committed &&
      results.root_clean &&
      results.second_outcome === "finished" &&
      results.one_session &&
      results.repeated_items === 0;
    if (!ok) process.exitCode = 1;
  } finally {
    await worker.stop();
    await platform.daemon.stop();
  }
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

const command = process.argv[2];
if (command === "prepare") await prepare();
else if (command === "run") await run();
else fail("usage: real-run.mjs prepare|run");
