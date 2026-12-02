import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const tags = new Map([
  ["E2E stub", "stub"],
  ["E2E real", "real"],
  ["Mac", "mac"],
  ["Manual", "manual"],
]);

export const registry = JSON.parse(readFileSync(new URL("./acceptance.json", import.meta.url)));
const specification = readFileSync(new URL("../docs/m1-specification.md", import.meta.url), "utf8");
const stories = specification.split(/^## [45]\. /m)[1];
const packages = new Set(
  [...specification.matchAll(/^\| (WP-\d{2}|[WG]\d) \|/gm)].map(([, id]) => id),
);
const expected = new Map();
let story;
for (const [, heading, number, tag] of stories.matchAll(
  /^### (US-\d+)\.|^(\d+)\. \[([^\]]+)\]/gm,
)) {
  if (heading) story = heading;
  else expected.set(`${story}.${number}`, tags.get(tag));
}
assert(expected.size > 0, "No acceptance tests found in the M1 specification");
for (const { id, tag, waitsFor, rustTests, needs, proof } of registry) {
  assert(expected.has(id), `Unknown or duplicate acceptance id: ${id}`);
  assert.equal(tag, expected.get(id), `Wrong tag for ${id}`);
  assert(
    Array.isArray(waitsFor) && waitsFor.every((pkg) => packages.has(pkg)),
    `Unknown dependency for ${id}`,
  );
  if (rustTests !== undefined) {
    assert(
      tag === "stub" && waitsFor.length === 0,
      `${id}: only a ready stub case names Rust tests`,
    );
    assert(
      Array.isArray(rustTests) &&
        rustTests.length > 0 &&
        rustTests.every((test) => /^[\w-]+(::[\w-]+)? \S+$/.test(test)) &&
        new Set(rustTests).size === rustTests.length,
      `${id}: rustTests names each test once as "<binary id> <test name>"`,
    );
  }
  if (needs !== undefined) {
    assert(
      typeof needs === "string" && needs.trim().length > 0 && needs.length <= 200,
      `${id}: needs says in words what is missing`,
    );
    assert(
      waitsFor.length === 0 && rustTests === undefined,
      `${id}: an entry that needs something waits for no package and has no proof yet`,
    );
  }
  if (proof !== undefined) {
    assert(
      id === "US-19.1" &&
        proof === "w7" &&
        waitsFor.length === 0 &&
        rustTests === undefined &&
        needs === undefined,
      `${id}: full W7 takes no other acceptance proof or dependency`,
    );
  }
  expected.delete(id);
}
assert.equal(expected.size, 0, `Acceptance ids missing from registry: ${[...expected.keys()]}`);
