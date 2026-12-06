import { execFileSync } from "node:child_process";
import { statSync } from "node:fs";
import { basename } from "node:path";

function output(program, args) {
  return execFileSync(program, args, {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "ignore"],
    timeout: 10_000,
  });
}

export function workerProcess(cli, state) {
  const status = output(cli, ["worker", "--state-dir", state, "status"]);
  const id = /^Worker:\s+(wkr_[0-9a-f]+)$/m.exec(status)?.[1];
  const pid = Number(/^Running:\s+yes, process (\d+)$/m.exec(status)?.[1]);
  if (!id || !Number.isSafeInteger(pid) || pid <= 1)
    throw new Error("the worker for " + state + " is not running");
  return { id, pid };
}

export function workerExecutable(pid) {
  if (process.platform === "linux") return `/proc/${pid}/exe`;
  if (process.platform !== "darwin") throw new Error("worker build check needs macOS or Linux");

  const files = output("/usr/sbin/lsof", ["-a", "-p", String(pid), "-d", "txt", "-FfDin"]);
  for (const file of files.split("\nftxt\n").slice(1)) {
    const path = /^n(.+)$/m.exec(file)?.[1];
    const dev = /^D(0x[0-9a-f]+)$/m.exec(file)?.[1];
    const inode = /^i(\d+)$/m.exec(file)?.[1];
    if (!path || basename(path) !== "gremlet" || !dev || !inode) continue;
    const current = statSync(path, { bigint: true });
    if (current.dev === BigInt(dev) && current.ino === BigInt(inode)) return path;
  }
  throw new Error(`cannot verify the executable mapped by worker process ${pid}`);
}

export function binaryCommit(binary) {
  return /\(([0-9a-f]{40})\)\s*$/.exec(output(binary, ["--version"]))?.[1] ?? null;
}

export function buildProblems(expected, builds) {
  return builds.flatMap(({ label, commit }) =>
    commit === expected && /^[0-9a-f]{40}$/.test(expected)
      ? []
      : [`${label}: ${commit ?? "unavailable"} (expected ${expected || "checkout commit"})`],
  );
}
