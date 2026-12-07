import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { appendFile, chmod, readdir, readFile, stat, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { expect, test } from "./fixtures.mjs";
import { freePort, host, installScript, release, targets } from "./install.mjs";

// The installer (deploy/install.sh) against a directory of release assets named as the Release
// workflow names them. Docker is a stand-in; see install.mjs.

const env = (text, name) => text.match(new RegExp("^" + name + "=(.*)$", "m"))?.[1];

test("smoke/install-preflight refuses a machine that is not ready before it changes anything", async ({
  scratch,
}) => {
  const { directory } = await release(resolve(scratch, "assets"));
  const machine = await host(scratch);
  const port = await freePort();
  const result = await machine.install(
    ["--address", "localhost", "--port", String(port), "--dir", resolve(machine.home, "gremlet")],
    { GREMLET_RELEASE_BASE: directory, FAKE_DOCKER_DOWN: "1" },
  );
  expect(result.code).not.toBe(0);
  expect(result.stderr).toContain("this machine is not ready");
  expect(result.stderr).toContain("daemon is not reachable");
  expect(await readdir(machine.home)).toEqual([]);
  expect(await machine.calls()).toEqual([]);
});

test("smoke/install-assets rejects an asset that does not match SHA256SUMS before it changes anything", async ({
  scratch,
}) => {
  const { directory } = await release(resolve(scratch, "assets"));
  await writeFile(
    resolve(directory, "gremlet-server.image.txt"),
    "ghcr.io/tmwh/gremlet/gremlet-server@sha256:" + "b".repeat(64) + "\n",
  );
  const machine = await host(scratch);
  const result = await machine.install(
    [
      "--address",
      "localhost",
      "--port",
      String(await freePort()),
      "--dir",
      resolve(machine.home, "gremlet"),
    ],
    { GREMLET_RELEASE_BASE: directory },
  );
  expect(result.code).not.toBe(0);
  expect(result.stderr).toContain("does not match its checksum");
  expect(await readdir(machine.home)).toEqual([]);
});

test("smoke/install-signature checks the manifest's signature when cosign is installed and stops on a bad one", async ({
  scratch,
}) => {
  const { directory } = await release(resolve(scratch, "assets"));
  const machine = await host(scratch);
  const record = resolve(scratch, "cosign-calls");
  await writeFile(
    resolve(machine.bin, "cosign"),
    '#!/bin/sh\necho "$*" >> ' + record + '\n[ -z "$FAKE_COSIGN_FAILS" ]\n',
  );
  await chmod(resolve(machine.bin, "cosign"), 0o755);
  const args = [
    "--address",
    "localhost",
    "--port",
    String(await freePort()),
    "--dir",
    resolve(machine.home, "gremlet"),
  ];

  const bad = await machine.install(args, {
    GREMLET_RELEASE_BASE: directory,
    FAKE_COSIGN_FAILS: "1",
  });
  expect(bad.code).not.toBe(0);
  expect(bad.stderr).toContain("signature of SHA256SUMS is not valid");
  expect(await readdir(machine.home)).toEqual([]);

  const recorded = await readFile(record, "utf8");
  expect(recorded).toContain("verify-blob");
  expect(recorded).toContain(
    "--certificate-identity https://github.com/tmwh/gremlet/.github/workflows/release.yml@refs/tags/v0.0.1",
  );
  expect(recorded).toContain(
    "--certificate-oidc-issuer https://token.actions.githubusercontent.com",
  );
});

test("smoke/install-archive the cli installs the binary for this machine from a verified archive", async ({
  scratch,
}) => {
  const { directory } = await release(resolve(scratch, "assets"));
  const machine = await host(scratch);
  const into = resolve(scratch, "tools");
  const installed = await machine.install(["cli", "--dir", into], {
    GREMLET_RELEASE_BASE: directory,
  });
  expect(installed.code, installed.stderr).toBe(0);
  expect(installed.stdout).toContain("Next: gremlet worker pair");
  const mode = (await stat(resolve(into, "gremlet"))).mode & 0o111;
  expect(mode).not.toBe(0);
  expect(execFileSync(resolve(into, "gremlet"), { encoding: "utf8" })).toMatch(
    /^gremlet-from-(aarch64|x86_64)-(apple-darwin|unknown-linux-(gnu|musl))\n$/,
  );

  for (const target of targets) {
    await writeFile(resolve(directory, "gremlet-cli-" + target + ".tar.gz"), "tampered");
  }
  const refused = await machine.install(["cli", "--dir", resolve(scratch, "other")], {
    GREMLET_RELEASE_BASE: directory,
  });
  expect(refused.code).not.toBe(0);
  expect(refused.stderr).toContain("does not match its checksum");
});

test("smoke/install-upgrade installing a newer version in the same directory keeps the secrets and restarts", async ({
  postgres,
  scratch,
}) => {
  const database = await postgres();
  const machine = await host(scratch, { databaseUrl: database.url });
  const port = await freePort();
  const directory = resolve(machine.home, "gremlet");
  const args = ["--address", "localhost", "--port", String(port), "--dir", directory];
  try {
    const first = await release(resolve(scratch, "v1"));
    const installed = await machine.install(args, { GREMLET_RELEASE_BASE: first.directory });
    expect(installed.code, installed.stderr).toBe(0);
    for (const setting of githubSettings)
      expect(
        serverEnvironment(await readFile(resolve(directory, "compose.yaml"), "utf8")),
      ).toContain(setting + ": ${" + setting + ":-}");
    await appendFile(
      resolve(directory, ".env"),
      "GREMLET_PUBLIC_URL=https://gremlet.example.com\n",
    );
    const before = await readFile(resolve(directory, ".env"), "utf8");

    const second = await release(resolve(scratch, "v2"), { image: "c".repeat(64) });
    const again = await machine.install(["--version", "v0.0.2", "--dir", directory], {
      GREMLET_RELEASE_BASE: second.directory,
    });
    expect(again.code, again.stderr).toBe(0);
    expect(again.stdout).toContain("upgrading it to v0.0.2 and keeping its secrets");
    const after = await readFile(resolve(directory, ".env"), "utf8");
    for (const name of [
      "POSTGRES_PASSWORD",
      "GREMLET_MASTER_KEY",
      "GREMLET_ADDRESS",
      "GREMLET_PORT",
      "GREMLET_PUBLIC_URL",
    ]) {
      expect(env(after, name)).toBe(env(before, name));
    }
    expect(env(after, "GREMLET_IMAGE")).toBe(second.reference);
    expect(await machine.calls()).toEqual([
      "pull",
      "up " + first.reference,
      "pull",
      "up " + second.reference,
    ]);
    const health = await fetch("http://127.0.0.1:" + port + "/healthz");
    assert.equal(health.status, 200);
  } finally {
    await machine.stop();
  }
});

const githubSettings = ["GREMLET_PUBLIC_URL", "GREMLET_GITHUB_URL", "GREMLET_GITHUB_API_URL"];

// The server service's environment block of a compose file.
const serverEnvironment = (compose) =>
  compose.match(/^ {2}server:\n(?:.*\n)*? {4}environment:\n((?: {6}.*\n)+)/m)?.[1] ?? "";

test("smoke/install-compose both compose files pass the GitHub settings to the server, empty when unset", async () => {
  const written = await readFile(installScript, "utf8");
  const source = await readFile(resolve(installScript, "../compose/compose.yaml"), "utf8");
  const example = await readFile(resolve(installScript, "../compose/.env.example"), "utf8");
  for (const [name, compose] of [
    ["install.sh", written.slice(written.indexOf("cat > compose.yaml"))],
    ["compose.yaml", source],
  ])
    for (const setting of githubSettings) {
      expect(serverEnvironment(compose), name + " passes " + setting).toContain(
        "      " + setting + ": ${" + setting + ":-}\n",
      );
      expect(example).toMatch(new RegExp("^" + setting + "=$", "m"));
    }
});

test("smoke/install-version the default version is the workspace version", async () => {
  const script = await readFile(installScript, "utf8");
  const cargo = await readFile(resolve(installScript, "../../Cargo.toml"), "utf8");
  const version = cargo.match(/^\[workspace\.package\][^[]*?^version = "([^"]+)"/ms)?.[1];
  expect(script.match(/^version_default=(.*)$/m)?.[1]).toBe("v" + version);
});

test("smoke/install-address the address picks how the instance is reached over https", async ({
  postgres,
  scratch,
}) => {
  const cases = [
    ["localhost", { profile: "", flags: "", url: (port) => "http://localhost:" + port }],
    [
      "gremlet.example.com",
      { profile: "proxy", flags: "", url: () => "https://gremlet.example.com" },
    ],
    [
      "gremlet.lan",
      { profile: "proxy", flags: "--internal-certs", url: () => "https://gremlet.lan" },
    ],
    [
      "192.168.1.20",
      { profile: "proxy", flags: "--internal-certs", url: () => "https://192.168.1.20" },
    ],
    [
      "box.tail1234.ts.net",
      { profile: "", flags: "", url: () => "https://box.tail1234.ts.net", tailscale: true },
    ],
  ];
  for (const [address, expected] of cases) {
    const machine = await host(resolve(scratch, address), { databaseUrl: (await postgres()).url });
    const assets = await release(resolve(scratch, address, "assets"));
    const port = await freePort();
    try {
      const result = await machine.install(
        ["--address", address, "--port", String(port), "--dir", resolve(machine.home, "gremlet")],
        { GREMLET_RELEASE_BASE: assets.directory },
      );
      expect(result.code, address + ": " + result.stderr).toBe(0);
      expect(result.stdout).toContain("is running at " + expected.url(port));
      expect(result.stdout.includes("tailscale serve --bg")).toBe(Boolean(expected.tailscale));
      const settings = await readFile(resolve(machine.home, "gremlet", ".env"), "utf8");
      expect(env(settings, "COMPOSE_PROFILES")).toBe(expected.profile);
      expect(env(settings, "GREMLET_PROXY_FLAGS")).toBe(expected.flags);
      expect(env(settings, "GREMLET_BIND")).toBe("127.0.0.1");
    } finally {
      await machine.stop();
    }
  }
});
