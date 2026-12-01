import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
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

function processHandle(program, args, env, cwd) {
  const child = spawn(program, args, { env, cwd, stdio: ["ignore", "pipe", "pipe"] });
  let status;
  let stdout = "";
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
  child.stderr.resume();
  return {
    get stdout() {
      return stdout;
    },
    get status() {
      return status;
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

export const test = base.extend({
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
          return `postgres://gremlet:e2e-only@${address}/${db}`;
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
  platform: async ({ postgres, scratch }, use) => {
    const database = await postgres();
    const env = { HOME: scratch, PATH: "/usr/bin:/bin" };
    const children = [];
    let daemon;
    let origin;
    let port = 0;
    let setupCode;
    const run = (program, args, vars = {}) => {
      const child = processHandle(program, args, { ...env, ...vars }, scratch);
      children.push(child);
      return child;
    };
    const startServer = async () => {
      daemon = run(server, [], {
        DATABASE_URL: database,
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
        worker(name) {
          const state = resolve(scratch, name);
          const args = ["worker", "--state-dir", state];
          return {
            async cli(...extra) {
              const result = await command(bin("gremlet"), [...args, ...extra], {
                cwd: scratch,
                env,
              });
              assert.equal(result.code, 0, `Worker command '${extra[0]}' failed`);
              return result.stdout;
            },
            run(...extra) {
              return run(bin("gremlet"), [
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
              return run(bin("gremlet"), [
                ...args,
                "pair",
                "--key-store",
                "file",
                "--server",
                origin,
              ]);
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
