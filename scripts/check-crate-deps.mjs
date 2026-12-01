#!/usr/bin/env node
// Checks the crate dependency rules of docs/architecture.md section 16.1 that
// cargo-deny bans cannot express: what a crate may depend on, as opposed to who
// may depend on a crate. Run it with `just crate-deps`.

import { execFileSync } from "node:child_process";

const metadata = JSON.parse(
  execFileSync("cargo", ["metadata", "--format-version", "1", "--locked"], {
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
  }),
);

const nameOf = new Map(metadata.packages.map((pkg) => [pkg.id, pkg.name]));
const members = new Set(metadata.workspace_members.map((id) => nameOf.get(id)));
const idOf = new Map(metadata.workspace_members.map((id) => [nameOf.get(id), id]));
const dependenciesOf = new Map(metadata.resolve.nodes.map((node) => [node.id, node.dependencies]));

const adapters = [...members].filter((name) => name.startsWith("gremlet-harness-")).sort();
const roles = ["gremlet-api", "gremlet-gateway", "gremlet-orchestrator"];
const workerSide = [
  "gremlet-harness",
  ...adapters,
  "gremlet-worker",
  "gremlet-cli",
  "gremlet-desktop-host",
  "gremlet-desktop",
];
const platformOnly = ["gremlet-db", "gremlet-ops", ...roles];
const databaseDriver = /^(sqlx|tokio-postgres|postgres|diesel)(-|$)/;

const violations = [];

for (const name of ["gremlet-core", "gremlet-ops", ...roles, ...workerSide, ...platformOnly]) {
  if (!members.has(name)) {
    violations.push(`${name} is named by a rule but is not a workspace member`);
  }
}
if (adapters.length === 0) {
  violations.push("no gremlet-harness-* adapter crate is a workspace member");
}

function workspaceDependencies(name) {
  return (dependenciesOf.get(idOf.get(name)) ?? [])
    .map((id) => nameOf.get(id))
    .filter((dep) => members.has(dep));
}

function everythingBelow(name) {
  const seen = new Set();
  const queue = [...(dependenciesOf.get(idOf.get(name)) ?? [])];
  while (queue.length > 0) {
    const id = queue.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    queue.push(...(dependenciesOf.get(id) ?? []));
  }
  return [...seen].map((id) => nameOf.get(id));
}

function dependsOnlyOn(name, allowed, rule) {
  for (const dep of workspaceDependencies(name)) {
    if (!allowed.includes(dep)) violations.push(`${name} depends on ${dep}: ${rule}`);
  }
}

function neverReaches(name, forbidden, rule) {
  for (const dep of everythingBelow(name)) {
    if (forbidden(dep)) violations.push(`${name} reaches ${dep}: ${rule}`);
  }
}

dependsOnlyOn("gremlet-core", [], "gremlet-core depends on nothing in the workspace");
dependsOnlyOn(
  "gremlet-ops",
  ["gremlet-core", "gremlet-db", "gremlet-store", "gremlet-integrations"],
  "gremlet-ops depends on core, db, store, and integrations only",
);
dependsOnlyOn(
  "gremlet-integrations",
  ["gremlet-core"],
  "gremlet-integrations depends on core only",
);

for (const role of roles) {
  neverReaches(role, (dep) => roles.includes(dep), "role crates never depend on each other");
}

for (const adapter of adapters) {
  dependsOnlyOn(adapter, ["gremlet-harness"], "adapters depend only on gremlet-harness");
}

for (const name of workerSide) {
  if (!adapters.includes(name)) {
    dependsOnlyOn(
      name,
      ["gremlet-core", "gremlet-proto", ...workerSide],
      "the worker side depends on core and proto only",
    );
  }
  neverReaches(
    name,
    (dep) => platformOnly.includes(dep),
    "the worker side never depends on db, ops, or a role crate",
  );
  neverReaches(
    name,
    (dep) => databaseDriver.test(dep),
    "the worker binary must not link a database driver",
  );
}

if (violations.length > 0) {
  console.error("Crate dependency rules violated (docs/architecture.md section 16.1):");
  for (const violation of [...new Set(violations)]) console.error(`  - ${violation}`);
  process.exit(1);
}
console.log(`Crate dependency rules hold for ${members.size} workspace crates.`);
