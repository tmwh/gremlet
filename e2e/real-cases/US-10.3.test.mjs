import assert from "node:assert/strict";
import { test } from "node:test";
import { attribution } from "./US-10.3.mjs";

const roster = [{ handle: "scout" }, { handle: "scribe" }];
const agents = [
  { id: "a-lead", kind: "lead", native_ref: "lead" },
  { id: "a-scout", kind: "subagent", native_ref: "subagent:toolu_1" },
  { id: "a-scribe", kind: "subagent", native_ref: "subagent:toolu_2" },
];
const events = [
  { seq: 1, kind: "message", agent: "a-lead" },
  { seq: 2, kind: "subagent.started", agent: "a-lead", handle: "scout", native_ref: "toolu_1" },
  { seq: 3, kind: "tool.call", agent: "a-scout" },
  { seq: 4, kind: "subagent.started", agent: "a-lead", handle: "scribe", native_ref: "toolu_2" },
  { seq: 5, kind: "message", agent: "a-scribe" },
];

test("a call per named subagent, each with its own attributed events, is proven", () => {
  const verdict = attribution({ roster, agents, events });
  assert.equal(verdict.ok, true, verdict.findings.join("; "));
  assert.equal(verdict.called, 2);
});

test("an event attributed to an agent outside the session is not accepted", () => {
  const stray = [...events, { seq: 6, kind: "message", agent: "a-ghost" }];
  assert.equal(attribution({ roster, agents, events: stray }).ok, false);
});

test("a roster agent the lead never called is not accepted", () => {
  const uncalled = events.filter((event) => event.handle !== "scribe");
  assert.equal(attribution({ roster, agents, events: uncalled }).ok, false);
});

test("a call with no session agent of its own is not accepted", () => {
  const orphaned = events.map((event) =>
    event.native_ref === "toolu_2" ? { ...event, native_ref: "toolu_9" } : event,
  );
  assert.equal(attribution({ roster, agents, events: orphaned }).ok, false);
});

test("a subagent that emitted nothing of its own is not accepted", () => {
  const silent = events.filter((event) => event.agent !== "a-scribe");
  assert.equal(attribution({ roster, agents, events: silent }).ok, false);
});

test("a team with no roster or no lead proves nothing", () => {
  assert.equal(attribution({ roster: [], agents, events }).ok, false);
  assert.equal(attribution({ roster, agents: agents.slice(1), events }).ok, false);
});
