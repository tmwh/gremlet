import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { chmod, mkdir, readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const exec = promisify(execFile);
const root = fileURLToPath(new URL("../", import.meta.url));
export const installScript = resolve(root, "deploy/install.sh");
export const serverBinary = resolve(
  root,
  process.env.CARGO_TARGET_DIR || "target",
  "debug",
  "gremlet-server",
);

export const targets = [
  "aarch64-apple-darwin",
  "x86_64-apple-darwin",
  "aarch64-unknown-linux-gnu",
  "x86_64-unknown-linux-gnu",
  "aarch64-unknown-linux-musl",
  "x86_64-unknown-linux-musl",
];

export async function freePort() {
  const probe = createServer();
  await new Promise((done) => probe.listen(0, "127.0.0.1", done));
  const { port } = probe.address();
  await new Promise((done) => probe.close(done));
  return port;
}

// A directory laid out as a release's assets are (docs/release.md): the CLI archives, the image
// reference, SHA256SUMS over them, and a stand-in for the Sigstore bundle. Nothing in it is real
// except the names, the checksum format, and the image reference's shape.
export async function release(directory, { image = "a".repeat(64) } = {}) {
  await mkdir(directory, { recursive: true });
  const files = [];
  for (const target of targets) {
    const name = "gremlet-cli-" + target + ".tar.gz";
    const content = resolve(directory, "gremlet-cli-" + target);
    await mkdir(content, { recursive: true });
    await writeFile(resolve(content, "gremlet"), "#!/bin/sh\necho gremlet-from-" + target + "\n");
    await chmod(resolve(content, "gremlet"), 0o755);
    await exec("tar", ["-czf", resolve(directory, name), "-C", directory, "gremlet-cli-" + target]);
    files.push(name);
  }
  const reference = "ghcr.io/tmwh/gremlet/gremlet-server@sha256:" + image;
  await writeFile(resolve(directory, "gremlet-server.image.txt"), reference + "\n");
  files.push("gremlet-server.image.txt");
  const lines = [];
  for (const name of files.sort()) {
    const digest = createHash("sha256")
      .update(await readFile(resolve(directory, name)))
      .digest("hex");
    lines.push(digest + "  " + name);
  }
  await writeFile(resolve(directory, "SHA256SUMS"), lines.join("\n") + "\n");
  await writeFile(resolve(directory, "SHA256SUMS.sigstore.json"), "{}\n");
  return { directory, reference };
}

const dockerShim = String.raw`#!/bin/sh
# A stand-in for docker in the install tests: it answers the questions the installer asks and, on
# "compose up", starts the real server binary against the test database with the installation's own
# .env, so the script's settings are exercised by the real server.
state=$FAKE_DOCKER_STATE
if [ "$1" = info ]; then [ -z "$FAKE_DOCKER_DOWN" ]; exit; fi
[ "$1" = compose ] || exit 1
shift
case $1 in
  version) echo 2.40.0 ;;
  pull) echo pull >> "$state/calls" ;;
  up)
    echo "up $(sed -n 's/^GREMLET_IMAGE=//p' .env)" >> "$state/calls"
    [ ! -f "$state/pid" ] || { kill "$(cat "$state/pid")" 2>/dev/null; while kill -0 "$(cat "$state/pid")" 2>/dev/null; do sleep 0.2; done; }
    . ./.env
    env -i DATABASE_URL="$FAKE_DOCKER_DATABASE" GREMLET_HOST=127.0.0.1 GREMLET_PORT="$GREMLET_PORT" \
      GREMLET_BLOB_DIRECTORY="$state/objects" \
      GREMLET_MASTER_KEY="$GREMLET_MASTER_KEY" "$FAKE_DOCKER_SERVER" >> "$state/server.log" 2>&1 </dev/null &
    echo $! > "$state/pid" ;;
  logs) cat "$state/server.log" ;;
esac
`;

// A host for the installer: its home directory, a PATH holding the stand-in docker, and what the
// installer would see. stop() ends the server the stand-in started.
export async function host(scratch, { databaseUrl } = {}) {
  const home = resolve(scratch, "home");
  const bin = resolve(scratch, "shims");
  const state = resolve(scratch, "docker-state");
  await Promise.all([home, bin, state].map((directory) => mkdir(directory, { recursive: true })));
  await writeFile(resolve(bin, "docker"), dockerShim);
  await chmod(resolve(bin, "docker"), 0o755);
  const env = {
    HOME: home,
    PATH: bin + ":/usr/bin:/bin:/usr/sbin:/sbin",
    FAKE_DOCKER_STATE: state,
    FAKE_DOCKER_DATABASE: databaseUrl ?? "",
    FAKE_DOCKER_SERVER: serverBinary,
  };
  return {
    home,
    bin,
    state,
    env,
    async install(args, extra = {}) {
      try {
        const { stdout, stderr } = await exec("sh", [installScript, ...args], {
          env: { ...env, ...extra },
          cwd: scratch,
          timeout: 150_000,
        });
        return { code: 0, stdout, stderr };
      } catch (error) {
        if (typeof error.code !== "number") throw error;
        return { code: error.code, stdout: error.stdout, stderr: error.stderr };
      }
    },
    async calls() {
      return (await readFile(resolve(state, "calls"), "utf8").catch(() => ""))
        .trim()
        .split("\n")
        .filter(Boolean);
    },
    async stop() {
      const pid = Number((await readFile(resolve(state, "pid"), "utf8").catch(() => "")).trim());
      if (pid) {
        try {
          process.kill(pid, "SIGTERM");
        } catch {
          // The server has already exited.
        }
      }
    },
  };
}
