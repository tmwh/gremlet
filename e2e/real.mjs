import { spawnSync } from "node:child_process";
import { accessSync, constants, mkdtempSync, rmSync, statSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { delimiter, isAbsolute, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
// Each harness runs on an API key (the scheduled job's way) or, with `--logins`, on the account
// already signed in under the person's own home: `loginHome` is that harness's configuration root
// there, and `loginProvider` is the provider a subscription login uses where it differs from the
// API key's. `loginModel` is the model of the login's provider when it is not the key's.
const harnesses = [
  {
    binary: "claude",
    key: "ANTHROPIC_API_KEY",
    model: "claude-haiku-4-5-20251001",
    loginHome: ".claude",
    settings: { DISABLE_AUTOUPDATER: "1", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1" },
  },
  {
    binary: "codex",
    key: "OPENAI_API_KEY",
    model: "gpt-6-luna",
    effort: "low",
    loginHome: ".codex",
  },
  {
    binary: "omp",
    key: "OPENAI_API_KEY",
    model: "openai/gpt-6-luna",
    effort: "low",
    loginHome: ".omp/agent",
    loginProvider: "openai-codex",
    loginModel: "openai-codex/gpt-6-luna",
    settings: { PI_SKIP_VERSION_CHECK: "1" },
  },
];

/** The absolute path of `binary` in `dirs`, or null. */
function found(binary, dirs) {
  for (const dir of dirs) {
    if (!dir) continue;
    const path = join(dir, binary);
    try {
      accessSync(path, constants.X_OK);
      return path;
    } catch {}
  }
  return null;
}

/** Runs `sql` against the database `url` names; true when psql accepted it. */
function psql(url, sql) {
  const result = spawnSync("psql", [url, "-v", "ON_ERROR_STOP=1", "-c", sql], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
  return result.status === 0 && !result.error;
}

/**
 * A database of this run's own for one case and harness, created next to the one `DATABASE_URL`
 * names, so that an instance can migrate it and no other case's schema is in its way. Null when
 * there is no database to derive from, or no psql to create one with: then the case runs against
 * `DATABASE_URL` as it is.
 */
function entryDatabase(id, harness) {
  const url = process.env.DATABASE_URL;
  if (!url) return null;
  const suffix = `${id}_${harness}`.toLowerCase().replace(/[^a-z0-9]+/g, "_");
  const name = `gremlet_real_${process.pid}_${suffix}`.slice(0, 63);
  const base = url.replace(/\/[^/?]*(?=$|\?)/, "/postgres");
  if (!psql(base, `CREATE DATABASE "${name}"`)) return null;
  return { name, url: url.replace(/\/[^/?]*(?=$|\?)/, `/${name}`) };
}

async function main(args) {
  const known = args.filter((arg) => arg !== "--plan" && arg !== "--logins");
  const plan = args.includes("--plan");
  const logins = args.includes("--logins");
  if (known.length) {
    console.error("Usage: node e2e/real.mjs [--plan] [--logins]");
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

  if (logins) {
    // The machine's own logins: each harness's configuration root under the person's home, kept
    // read-mostly by the case (its HOME is still a fresh directory below), and no key at all.
    const home = homedir();
    for (const harness of harnesses) {
      harness.loginPath = join(home, harness.loginHome);
      if (!statSync(harness.loginPath, { throwIfNoEntry: false })?.isDirectory()) {
        console.error(
          `Not signed in: ${harness.binary} has no configuration root at ${harness.loginPath}.`,
        );
        return 1;
      }
    }
  } else if (harnesses.some(({ key }) => !process.env[key]?.trim())) {
    console.log("Skipped: configure both ANTHROPIC_API_KEY and OPENAI_API_KEY. No real tests ran.");
    return 0;
  }

  // The pinned harness directory the workflow installs; on a person's machine the binaries are
  // wherever that person installed them, so `--logins` falls back to PATH.
  const bin = process.env.GREMLET_REAL_BIN_DIR;
  if (!bin && !logins) {
    console.error("Set GREMLET_REAL_BIN_DIR to the absolute path of the pinned harness directory.");
    return 1;
  }
  if (bin && !isAbsolute(bin)) {
    console.error("Set GREMLET_REAL_BIN_DIR to the absolute path of the pinned harness directory.");
    return 1;
  }
  const path = [bin, process.env.PATH].filter(Boolean).join(delimiter);
  const dirs = (bin ? [bin] : []).concat((process.env.PATH ?? "").split(delimiter));
  for (const harness of harnesses) {
    harness.path = found(harness.binary, dirs);
    if (!harness.path) {
      console.error(`Missing or non-executable harness binary: ${harness.binary}.`);
      return 1;
    }
  }
  if (!logins) {
    // The pinned install ships the Linux sandbox helpers the Codex adapter starts there.
    for (const binary of ["codex-code-mode-host", "codex-exec-server", "bwrap"]) {
      if (!found(binary, [bin])) {
        console.error(`Missing or non-executable pinned binary: ${binary}.`);
        return 1;
      }
    }
  }

  let failed = false;
  for (const { id, target } of ready) {
    for (const harness of harnesses) {
      const { binary, key, effort, settings } = harness;
      const model = logins ? (harness.loginModel ?? harness.model) : harness.model;
      const home = mkdtempSync(join(tmpdir(), "gremlet-real-"));
      try {
        const env = {
          PATH: path,
          HOME: home,
          TMPDIR: home,
          GREMLET_CONTRACT_HARNESS: binary === "claude" ? "claude-code" : binary,
          GREMLET_REAL_ID: id,
          GREMLET_REAL_HARNESS: binary,
          GREMLET_REAL_HARNESS_PATH: harness.path,
          GREMLET_REAL_MODEL: model,
          ...(effort ? { GREMLET_REAL_EFFORT: effort } : {}),
          ...settings,
        };
        if (logins) {
          env.GREMLET_REAL_ACCOUNT_HOME = harness.loginPath;
          if (harness.loginProvider) env.GREMLET_REAL_PROVIDER = harness.loginProvider;
        } else {
          env[key] = process.env[key];
        }
        // A case that drives a real platform needs the database and the built binaries the job
        // provides, and the server it starts needs USER; nothing else of the caller's environment
        // reaches it.
        for (const name of [
          "USER",
          "CARGO_TARGET_DIR",
          "GREMLET_REAL_CASE_TIMEOUT_MS",
          "GREMLET_REAL_WAIT_MS",
        ]) {
          if (process.env[name]) env[name] = process.env[name];
        }
        // Every case that drives a platform gets a database of its own, because an instance
        // migrates the database it is given and a second case in the same one cannot start.
        const database = entryDatabase(id, binary);
        if (database) env.DATABASE_URL = database.url;
        try {
          const result = spawnSync(process.execPath, [target], {
            cwd: root,
            env,
            encoding: "utf8",
            stdio: ["ignore", "pipe", "pipe"],
            timeout: Number(process.env.GREMLET_REAL_CASE_TIMEOUT_MS || 120_000),
            killSignal: "SIGKILL",
          });
          const output = [result.stdout ?? "", result.stderr ?? ""].join("");
          const passed = result.status === 0 && !result.error;
          const account = logins ? `, login ${harness.loginHome}` : "";
          console.log(`${passed ? "Passed" : "Failed"} ${id} [${binary}${account}].`);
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
          if (database) psql(database.url, `DROP DATABASE IF EXISTS "${database.name}"`);
        }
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
