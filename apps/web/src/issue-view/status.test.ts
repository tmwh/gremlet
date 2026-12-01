import { expect, test } from "vitest";
import { runStatus } from "./status";

test("a run that ended at a login's limit says why it waits", () => {
  const run = {
    id: "run_1",
    state: "ended",
    outcome: "waiting",
    started_at: "2026-12-01T10:00:00Z",
    note: null,
    outcome_detail: null,
  };
  const wait = { id: "wait_1", kind: "timer", due_at: "2026-12-01T15:00:00Z" };
  const text =
    "This worker's anthropic login for claude_code reached its limit, which lifts at 15:00.";
  const status = runStatus({
    issue: { id: "iss_1", assignee_team_id: "team_1", project_id: "prj_1" },
    run: run as never,
    holds: [],
    waits: [wait as never],
    workers: [],
    steps: [],
    limitNotice: { text, at: "2026-12-01T10:05:00Z" },
  });
  expect(status).toEqual({ kind: "waiting", waits: [wait], note: text });
  const earlier = runStatus({
    issue: { id: "iss_1", assignee_team_id: "team_1", project_id: "prj_1" },
    run: run as never,
    holds: [],
    waits: [wait as never],
    workers: [],
    steps: [],
    limitNotice: { text, at: "2026-12-01T09:00:00Z" },
  });
  expect(earlier).toEqual({ kind: "waiting", waits: [wait], note: undefined });
});

test("a queued run that waits for a provider's key names the provider", () => {
  const run = {
    id: "run_1",
    state: "queued",
    started_at: null,
    blocked_reason: "provider_key_missing",
    blocked_provider: "google",
  };
  const status = runStatus({
    issue: { id: "iss_1", assignee_team_id: "team_1", project_id: "prj_1" },
    run: run as never,
    holds: [],
    waits: [],
    workers: [],
    steps: [],
  });
  expect(status).toMatchObject({
    kind: "queued",
    reason: "provider_key_missing",
    provider: "google",
  });
});
