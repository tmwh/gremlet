import { expect, test } from "vitest";
import { attempt, mine, openRequests, requestId, requestNote } from "./requests";
import { runStatus } from "./status";

const ask = (id: string, created_at: string, state = "open") =>
  ({ id, created_at, state, kind: "question", prompt: `Question ${id}`, options: [] }) as never;
const approval = (id: string, created_at: string, extra: object = {}) =>
  ({
    id,
    created_at,
    state: "pending",
    gate: null,
    operation: "comment_add",
    arguments: { body: "x" },
    summary: `Approval ${id}`,
    ...extra,
  }) as never;

test("open asks and pending approvals wait in the order they were asked", () => {
  const requests = openRequests(
    [ask("ask_2", "2026-12-01T10:02:00Z"), ask("ask_old", "2026-12-01T09:00:00Z", "answered")],
    [
      approval("apr_1", "2026-12-01T10:01:00Z"),
      approval("apr_old", "2026-12-01T09:00:00Z", { state: "approved" }),
    ],
  );
  expect(requests.map((request) => request.type)).toEqual(["approval", "ask"]);
  expect(requests.map(requestNote)).toEqual(["Approval apr_1", "Question ask_2"]);
});

test("a harness permission reads as the tool and what it was used on", () => {
  expect(attempt({ operation: "shell", arguments: { command: "ls -la" } })).toEqual({
    tool: "shell",
    target: "ls -la",
  });
  expect(attempt({ operation: "edit", arguments: { paths: ["a.ts", "b.ts"] } }).target).toBe(
    "a.ts, b.ts",
  );
  expect(attempt({ operation: "mcp", arguments: { server: "github", tool: "merge" } }).target).toBe(
    "github · merge",
  );
  expect(attempt({ operation: "think", arguments: {} }).target).toBeUndefined();
  const permission = {
    type: "approval" as const,
    approval: approval("apr_2", "2026-12-01T10:00:00Z", {
      gate: "harness_permission",
      operation: "shell",
      arguments: { command: "rm -rf build" },
      summary: 'shell {"command":"rm -rf build"}',
    }),
  };
  expect(requestNote(permission)).toBe("shell: rm -rf build");
});

test("an open request puts the issue in Needs you with the question as the reason", () => {
  const status = runStatus({
    issue: { id: "iss_1", assignee_team_id: "team_1", project_id: "prj_1" },
    run: { id: "run_1", state: "ended", outcome: "finished" } as never,
    holds: [],
    waits: [{ id: "wait_1", kind: "ask" } as never],
    workers: [],
    steps: [],
    request: "Which cache should the service use?",
  });
  expect(status).toEqual({ kind: "needs", note: "Which cache should the service use?" });
  const working = runStatus({
    issue: { id: "iss_1", assignee_team_id: "team_1", project_id: "prj_1" },
    run: { id: "run_2", state: "running", started_at: "2026-12-01T10:00:00Z" } as never,
    holds: [],
    waits: [],
    workers: [],
    steps: [],
    request: "Which cache should the service use?",
  });
  expect(working.kind).toBe("working");
});

test("the inbox lists only what the member can act on now", () => {
  const asks = [
    { ...(ask("ask_mine", "2026-12-01T10:00:00Z") as object), answerable_by_member_id: "mem_me" },
    {
      ...(ask("ask_theirs", "2026-12-01T10:01:00Z") as object),
      answerable_by_member_id: "mem_other",
    },
  ] as never[];
  const approvals = [
    approval("apr_mine", "2026-12-01T10:02:00Z", {
      decidable_by_member_id: "mem_me",
      expires_at: "2026-12-02T10:00:00Z",
    }),
    approval("apr_expired", "2026-12-01T10:03:00Z", {
      decidable_by_member_id: "mem_me",
      expires_at: "2026-12-01T11:00:00Z",
    }),
  ];
  const now = Date.parse("2026-12-01T12:00:00Z");
  expect(mine(openRequests(asks, approvals), "mem_me", now).map(requestId)).toEqual([
    "ask_mine",
    "apr_mine",
  ]);
  expect(mine(openRequests(asks, approvals), undefined, now)).toEqual([]);
});
