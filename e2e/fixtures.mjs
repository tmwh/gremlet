import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { test as base, expect } from "@playwright/test";

const exec = promisify(execFile);
const root = fileURLToPath(new URL("../", import.meta.url));
const bin = (name) => resolve(root, process.env.CARGO_TARGET_DIR || "target", "debug", name);
const server = bin("gremlet-server");
// The master key every test server seals under: 32 bytes in base64, for tests only.
export const masterKey = Buffer.alloc(32, 0x2e).toString("base64");
const stubScript = resolve(root, "crates/gremlet-harness/src/stub/contract-script.json");

export const admin = {
  name: "Acceptance Admin",
  email: "admin@example.test",
  password: "fixture-password-only",
  organization: { name: "Acceptance", slug: "acceptance", issue_prefix: "E2E" },
};

async function command(program, args, options) {
  try {
    const { stdout, stderr } = await exec(program, args, { timeout: 15_000, ...options });
    return { code: 0, stdout, stderr };
  } catch (error) {
    if (typeof error.code === "number") {
      return { code: error.code, stdout: error.stdout, stderr: error.stderr };
    }
    throw new Error(
      `${program} could not finish (${error.code ?? error.signal ?? "unknown error"})`,
    );
  }
}

function processHandle(program, args, env, cwd, captureStderr = false) {
  const child = spawn(program, args, { env, cwd, stdio: ["ignore", "pipe", "pipe"] });
  let status;
  let stdout = "";
  let stderr = "";
  const exited = new Promise((done) => {
    child.once("error", (error) => {
      status = error.code ?? "spawn error";
      done();
    });
    child.once("close", (code, signal) => {
      status ??= code ?? signal;
      done();
    });
  });
  child.stdout.setEncoding("utf8").on("data", (text) => {
    stdout = (stdout + text).slice(-64 * 1024);
  });
  if (captureStderr) {
    child.stderr.setEncoding("utf8").on("data", (text) => {
      stderr = (stderr + text).slice(-64 * 1024);
    });
  } else {
    child.stderr.resume();
  }
  return {
    get stdout() {
      return stdout;
    },
    get status() {
      return status;
    },
    get stderr() {
      return stderr;
    },
    async stop() {
      if (status === undefined) child.kill("SIGTERM");
      const kill = setTimeout(() => child.kill("SIGKILL"), 5_000);
      try {
        await exited;
      } finally {
        clearTimeout(kill);
      }
    },
  };
}

async function freePort() {
  const probe = createServer();
  await new Promise((done) => probe.listen(0, "127.0.0.1", done));
  const { port } = probe.address();
  await new Promise((done) => probe.close(done));
  return port;
}

export const test = base.extend({
  // Extra environment for the server: an object, or a function of the instance's origin, which
  // then gets a fixed port chosen before it starts.
  platformEnv: async ({ browserName: _browserName }, use) => {
    await use({});
  },
  // What the fake GitHub holds when it starts, in the shape gremlet-fake-github --seed reads:
  // repositories with branches and pull requests, their checks and reviews. None by default.
  githubSeed: async ({ browserName: _browserName }, use) => {
    await use(null);
  },
  // The fake GitHub of the Rust tests as a process (gremlet-fake-github): creating the App from
  // a manifest, installing it, and the API the platform calls. It gives its URL and the pull
  // requests the seed opened, each with its repository, number, and head commit.
  githubFake: async ({ scratch, githubSeed }, use) => {
    const args = [];
    if (githubSeed) {
      const file = resolve(scratch, "github-seed.json");
      await writeFile(file, JSON.stringify(githubSeed));
      args.push("--seed", file);
    }
    const fake = processHandle(
      bin("gremlet-fake-github"),
      args,
      { PATH: "/usr/bin:/bin" },
      scratch,
    );
    const announcement = () =>
      fake.stdout
        .split("\n")
        .slice(0, -1)
        .find((line) => line.includes('"url"'));
    try {
      await expect
        .poll(
          () => {
            assert.equal(fake.status, undefined, "The fake GitHub exited before listening");
            return announcement();
          },
          { message: "The fake GitHub did not announce its address", timeout: 20_000 },
        )
        .toBeTruthy();
      const { url, pulls } = JSON.parse(announcement());
      await use({ url, pulls });
    } finally {
      await fake.stop();
    }
  },
  postgres: [
    async ({ browserName: _browserName }, use) => {
      const project = `gremlet-e2e-${randomUUID()}`;
      const compose = async (...args) => {
        const result = await command(
          "docker",
          ["compose", "-f", resolve(root, "e2e/postgres.yml"), "-p", project, ...args],
          { timeout: 120_000 },
        );
        assert.equal(result.code, 0, `Postgres fixture: docker compose ${args[0]} failed`);
        return result.stdout.trim();
      };
      try {
        await compose("up", "-d", "--wait", "--wait-timeout", "60");
        const address = await compose("port", "postgres", "5432");
        assert.match(address, /^127\.0\.0\.1:\d+$/);
        await use(async () => {
          const db = `test_${randomUUID().replaceAll("-", "")}`;
          await compose("exec", "-T", "postgres", "createdb", "-U", "gremlet", db);
          return {
            url: `postgres://gremlet:e2e-only@${address}/${db}`,
            sql: (statement) =>
              compose(
                "exec",
                "-T",
                "postgres",
                "psql",
                "-XAt",
                "-v",
                "ON_ERROR_STOP=1",
                "-U",
                "gremlet",
                "-d",
                db,
                "-c",
                statement,
              ),
          };
        });
      } finally {
        await compose("down", "--volumes", "--timeout", "5");
      }
    },
    { scope: "worker", timeout: 150_000 },
  ],
  scratch: async ({ browserName: _browserName }, use) => {
    const dir = await mkdtemp("/tmp/gremlet-e2e-");
    try {
      await use(dir);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  },
  platform: async ({ postgres, scratch, platformEnv }, use) => {
    const database = await postgres();
    let port = 0;
    let extra = platformEnv;
    if (typeof platformEnv === "function") {
      port = await freePort();
      extra = platformEnv(`http://localhost:${port}`);
    }
    const env = { HOME: scratch, PATH: "/usr/bin:/bin", ...extra };
    const children = [];
    let daemon;
    let origin;
    let setupCode;
    const run = (program, args, vars = {}) => {
      const child = processHandle(program, args, { ...env, ...vars }, scratch);
      children.push(child);
      return child;
    };
    const startServer = async () => {
      daemon = run(server, [], {
        DATABASE_URL: database.url,
        GREMLET_MASTER_KEY: masterKey,
        GREMLET_HOST: "127.0.0.1",
        GREMLET_PORT: String(port),
      });
      await expect
        .poll(
          () => {
            assert.equal(daemon.status, undefined, "Server exited before listening");
            return daemon.stdout.match(/"address":"127\.0\.0\.1:(\d+)"/)?.[1];
          },
          { message: "Server did not announce its listen address", timeout: 20_000 },
        )
        .toBeTruthy();
      port = Number(daemon.stdout.match(/"address":"127\.0\.0\.1:(\d+)"/)[1]);
      origin = `http://localhost:${port}`;
      setupCode = daemon.stdout.match(/"setup_code":"([^"]+)"/)?.[1];
      const healthy = await fetch(`${origin}/healthz`, { signal: AbortSignal.timeout(5_000) });
      assert.equal(healthy.status, 200, "Server health check");
      await healthy.text();
    };
    const call = async (path, { method = "GET", data, status = 200, headers } = {}) => {
      const response = await fetch(new URL(path, origin), {
        method,
        signal: AbortSignal.timeout(5_000),
        headers: { "Content-Type": "application/json", ...headers },
        body: JSON.stringify(data),
      });
      assert.equal(response.status, status, `${method} ${path}`);
      return response.json();
    };
    try {
      await startServer();
      await use({
        get origin() {
          return origin;
        },
        get setupCode() {
          assert.ok(setupCode, "Server did not issue a setup code");
          return setupCode;
        },
        call,
        memberCli(args, vars) {
          const child = processHandle(bin("gremlet"), args, { ...env, ...vars }, scratch, true);
          children.push(child);
          return child;
        },
        async addMember(organizationId) {
          assert.match(organizationId, /^org_[0-9a-f]{32}$/);
          const orgUuid = organizationId.slice(4);
          const userId = randomUUID();
          const memberId = randomUUID();
          const email = `member-${userId}@example.test`;
          const id = await database.sql(`
            WITH fixture_user AS (
              INSERT INTO app_user (id, name, email, password_hash)
              SELECT '${userId}', 'Acceptance Member', '${email}', u.password_hash
              FROM app_user AS u JOIN member AS m ON m.user_id = u.id
              WHERE m.org_id = '${orgUuid}' AND m.role = 'owner'
                AND u.email = 'admin@example.test' AND u.password_hash IS NOT NULL
              RETURNING id
            ),
            fixture_member AS (
              INSERT INTO member (id, org_id, user_id, role)
              SELECT '${memberId}', '${orgUuid}', id, 'member' FROM fixture_user
              RETURNING id
            )
            SELECT id FROM fixture_member;
          `);
          assert.equal(id, memberId, "The fixture owner must exist in the test organization");
          return {
            email,
            password: admin.password,
            memberId: `mem_${memberId.replaceAll("-", "")}`,
          };
        },
        async addOrganization(name, role = "member") {
          const orgId = randomUUID();
          const memberId = randomUUID();
          const slug = name.toLowerCase().replaceAll(/[^a-z0-9]+/g, "-");
          const id = await database.sql(`
            WITH fixture_org AS (
              INSERT INTO organization (id, slug, name, issue_prefix)
              VALUES ('${orgId}', '${slug}', '${name}', 'SIDE')
              RETURNING id
            ),
            fixture_member AS (
              INSERT INTO member (id, org_id, user_id, role)
              SELECT '${memberId}', o.id, u.id, '${role}'
              FROM fixture_org AS o, app_user AS u WHERE u.email = 'admin@example.test'
              RETURNING id
            )
            SELECT id FROM fixture_member;
          `);
          assert.equal(id, memberId, "The fixture owner must exist to join a second organization");
          return `org_${orgId.replaceAll("-", "")}`;
        },
        async setup() {
          assert.ok(setupCode, "Server did not issue a setup code");
          const { token, organizations } = await call("/v1/setup", {
            method: "POST",
            status: 201,
            data: { ...admin, client: "cli", setup_code: setupCode },
          });
          assert.ok(token && organizations.length === 1, "Setup did not return a CLI session");
          return (path, options) =>
            call(path, {
              ...options,
              headers: {
                Authorization: `Bearer ${token}`,
                "Gremlet-Organization": organizations[0].id,
              },
            });
        },
        async restart() {
          await daemon.stop();
          await startServer();
        },
        async workerProtocolMinor(workerId) {
          assert.match(workerId, /^wkr_[0-9a-f]{32}$/);
          const minor = await database.sql(
            `SELECT protocol_minor FROM worker WHERE id = '${workerId.slice(4)}'`,
          );
          return minor === "" ? null : Number(minor);
        },
        async workerCheckpoint(runId, workerId) {
          assert.match(runId, /^run_[0-9a-f]{32}$/);
          assert.match(workerId, /^wkr_[0-9a-f]{32}$/);
          const checkpoint = await database.sql(
            `SELECT json_build_object('bytes', size, 'git_operation', git_operation)
               FROM workspace_checkpoint
              WHERE run_id = '${runId.slice(4)}' AND worker_id = '${workerId.slice(4)}'
                AND kind IN ('auto', 'run_end') AND size > 0
              ORDER BY size DESC, seq DESC LIMIT 1`,
          );
          return checkpoint ? JSON.parse(checkpoint) : null;
        },
        // Stores a copy of the issue's latest workspace checkpoint as a leftover, as a worker
        // that came back after a forced end would, and returns its id.
        async leftover(issueId) {
          assert.match(issueId, /^iss_[0-9a-f]{32}$/);
          const id = await database.sql(`
            WITH stored AS (
              INSERT INTO workspace_checkpoint
                (id, org_id, workspace_id, seq, kind, worker_id, run_id, attempt, base_ref,
                 tree_id, bundle_hash, chunks, size, skipped, base_id, git_operation)
              SELECT gen_random_uuid(), c.org_id, c.workspace_id,
                (SELECT max(seq) + 1 FROM workspace_checkpoint WHERE workspace_id = w.id),
                'leftover', c.worker_id, c.run_id, c.attempt, c.base_ref, c.tree_id,
                c.bundle_hash, c.chunks, c.size, c.skipped, c.base_id, c.git_operation
              FROM workspace AS w JOIN workspace_checkpoint AS c ON c.id = w.last_checkpoint_id
              WHERE w.issue_id = '${issueId.slice(4)}'
              RETURNING id
            )
            SELECT 'ckp_' || replace(id::text, '-', '') FROM stored;
          `);
          assert.match(id, /^ckp_[0-9a-f]{32}$/, "The issue's workspace must have a checkpoint");
          return id;
        },
        // The checkpoints of an issue's workspace in order, with the workspace's latest.
        async checkpoints(issueId) {
          assert.match(issueId, /^iss_[0-9a-f]{32}$/);
          const id = (column) => `'ckp_' || replace(${column}::text, '-', '')`;
          const run = (column) => `'run_' || replace(${column}::text, '-', '')`;
          return JSON.parse(
            await database.sql(`
              SELECT json_build_object(
                'latest', (SELECT ${id("last_checkpoint_id")} FROM workspace
                           WHERE issue_id = '${issueId.slice(4)}'),
                'items', coalesce(json_agg(json_build_object(
                  'id', ${id("c.id")}, 'kind', c.kind, 'run_id', ${run("c.run_id")},
                  'base_id', ${id("c.base_id")}, 'decided', c.decided_at IS NOT NULL)
                  ORDER BY c.seq), '[]'))
              FROM workspace AS w JOIN workspace_checkpoint AS c ON c.workspace_id = w.id
              WHERE w.issue_id = '${issueId.slice(4)}'
            `),
          );
        },
        worker(name, program = bin("gremlet")) {
          const state = resolve(scratch, name);
          const args = ["worker", "--state-dir", state];
          return {
            async cli(...extra) {
              const result = await command(program, [...args, ...extra], {
                cwd: scratch,
                env,
              });
              assert.equal(result.code, 0, `Worker command '${extra[0]}' failed`);
              return result.stdout;
            },
            run(...extra) {
              return run(program, [
                ...args,
                "run",
                "--reconnect-min-ms",
                "50",
                "--reconnect-max-ms",
                "250",
                ...extra,
              ]);
            },
            pair() {
              return run(program, [...args, "pair", "--key-store", "file", "--server", origin]);
            },
            async enroll(token) {
              const file = resolve(scratch, `${name}-enrollment`);
              await writeFile(file, token, { mode: 0o600 });
              try {
                await this.cli(
                  "enroll",
                  "--key-store",
                  "file",
                  "--server",
                  origin,
                  "--token-file",
                  file,
                );
              } finally {
                await rm(file, { force: true });
              }
            },
          };
        },
      });
    } finally {
      for (const child of children.reverse()) await child.stop();
    }
  },
  configServer: async ({ scratch }, use) => {
    await use((vars, ...args) =>
      command(server, args, { cwd: scratch, env: { HOME: scratch, ...vars } }),
    );
  },
  stub: async ({ scratch }, use) => {
    await use({ program: bin("gremlet-stub-harness"), script: stubScript, cwd: scratch });
  },
});

export { expect };
