import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");

function sources(...folders: string[]): string[] {
  const files: string[] = [];
  const walk = (path: string) => {
    for (const name of readdirSync(path)) {
      const child = join(path, name);
      if (statSync(child).isDirectory()) {
        if (name !== "node_modules" && name !== "dist" && name !== "generated") walk(child);
      } else if (
        /\.(ts|tsx)$/.test(name) &&
        !/\.(test|spec)\.(ts|tsx)$/.test(name) &&
        !name.endsWith(".gen.ts")
      ) {
        files.push(child);
      }
    }
  };
  for (const folder of folders) walk(join(root, folder));
  return files;
}

// The primitives a client makes a request with. Everything the web and desktop clients do has to
// reach the platform through one of these, and through it through `/v1`.
const primitives = [
  /\bfetch\(/,
  /new WebSocket\(/,
  /new EventSource\(/,
  /createFetchEventSource\(/,
];

// Every `/v1` path a source names, with template and REST parameters collapsed and the
// punctuation a literal's surroundings leave behind removed.
function paths(source: string): string[] {
  return [...source.matchAll(/["'`( ](\/v1\/[A-Za-z0-9_${}./:-]*)/g)]
    .map((match) => match[1] ?? "")
    .map((path) => path.replace(/\$\{[^}]*\}/g, "{}").replace(/:[a-z_]+/g, "{}"))
    .map((path) => path.replace(/[.,;]*$/, "").replace(/\/+$/, ""))
    .filter((path) => path.length > 3);
}

// The two addresses a person without a session uses to set a new password. The platform serves
// them (crates/gremlet-api/src/session.rs, routed in lib.rs) but they belong to no operation and
// so are absent from the registry the generated spec is made from. Both answer one text for a
// link that is wrong, used, or expired, and neither is reachable with a session.
const publicAddresses = new Set(["/v1/password-reset", "/v1/password-reset/lookup"]);

function served(openapi: { paths: Record<string, unknown> }, path: string): boolean {
  if (publicAddresses.has(path)) return true;
  return (
    path in openapi.paths ||
    Object.keys(openapi.paths).some((route) => route.startsWith(`${path}/`))
  );
}

test("US-03.4, CLI-0: every call the clients make goes to a route the platform serves", () => {
  const openapi = JSON.parse(readFileSync(join(root, "api/openapi.json"), "utf8")) as {
    paths: Record<string, unknown>;
  };
  // The transport package wraps the primitives and takes its URL from its caller, so it is no
  // call site of its own; it is walked anyway, so that any route it did name is checked too.
  const files = sources("apps/web/src", "apps/desktop/host/src", "packages/api-client/src");
  const transports = sources("packages/sync/src");
  expect(files.length).toBeGreaterThan(50);
  const unknown: string[] = [];
  let calls = 0;
  for (const file of [...files, ...transports]) {
    const source = readFileSync(file, "utf8");
    const name = file.slice(root.length + 1);
    const makes =
      !transports.includes(file) && primitives.some((primitive) => primitive.test(source));
    const found = paths(source);
    if (makes) {
      calls += 1;
      // A client's only requests are the platform's own, and its only other read is whether the
      // instance is up: liveness carries no action.
      const liveness = source.includes("/healthz");
      expect(
        found.length > 0 || liveness,
        `${name} makes a request without naming a /v1 path`,
      ).toBe(true);
    }
    for (const path of found) {
      if (!served(openapi, path)) unknown.push(`${name}: ${path}`);
    }
  }
  expect(calls, "the clients make requests at all").toBeGreaterThan(5);
  expect(unknown, "a path no route serves").toEqual([]);
});
