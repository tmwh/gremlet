import { expect, test } from "vitest";
import {
  buildConversation,
  type Comment,
  filterSession,
  isUnread,
  stepTarget,
  wholeSession,
} from "./conversation-model";
import type { TranscriptEvent } from "./transcript-feed";

let seq = 0;
const at = (second: number) => `2026-12-01T10:00:${String(second).padStart(2, "0")}Z`;
const event = (kind: string, second: number, payload: unknown, item_id = "", run_id = "run_1") =>
  ({
    seq: ++seq,
    kind,
    item_id,
    run_id,
    agent: kind.startsWith("run.") ? null : "sga_lead",
    backfilled: false,
    occurred_at: at(second),
    payload,
  }) as TranscriptEvent;
const comment = (
  id: string,
  second: number,
  delivery: Comment["delivery"],
  state: Comment["delivery_state"],
) =>
  ({
    id,
    issue_id: "iss_1",
    author_member_id: "mem_1",
    body: id,
    created_at: at(second),
    delivery,
    delivery_state: state,
    mentions: [],
  }) as Comment;

test("US-13.1 orders people's comments and the team's output, with steps paired and a steer placed where it was read", () => {
  seq = 0;
  const events = [
    event("run.started", 1, { inputs: ["comment"] }),
    event("input", 2, { source: "trigger", text: "go" }),
    event("message", 3, { text: "starting", final: false }, "m1"),
    event("usage", 3, { input_tokens: 200, output_tokens: 20 }),
    event("reasoning", 4, { text: "Check the tests first." }, "r1"),
    event(
      "tool.call",
      4,
      { name: "shell", origin: "builtin", input: { command: "sleep 6\nmore" } },
      "t1",
    ),
    event("tool.result", 10, { status: "ok", output: "", duration_ms: null }, "t1"),
    event("steer.accepted", 10, { comment_id: "cmt_steer", text: "use blue" }),
    event("message", 11, { text: "after: use blue", final: true }, "m2"),
    event("run.ended", 12, { outcome: "finished", duration_ms: 11000 }),
  ];
  const entries = buildConversation({
    events,
    comments: [
      comment("cmt_trigger", 0, "trigger", "delivered"),
      comment("cmt_steer", 5, "steer", "accepted"),
      comment("cmt_pending", 6, "steer", "pending"),
      comment("cmt_delivered", 6, "steer", "delivered"),
      comment("cmt_canceled", 6, "steer", "canceled"),
      {
        ...comment("cmt_agent", 11, "trigger", "accepted"),
        author_member_id: null,
        author_agent_id: "agt_1",
      },
    ],
    live: [{ item_id: "m3", agent: "lead", kind: "message", run_id: "run_1", text: "stream" }],
    hasTeam: true,
    liveSince: at(1),
  });
  expect(
    entries.map((entry) => (entry.type === "comment" ? entry.comment.id : entry.type)),
  ).toEqual(["cmt_trigger", "run", "message", "work", "cmt_steer", "message", "message"]);
  const [, run, , work, steer, , live] = entries;
  expect(run).toMatchObject({ number: 1, outcome: "finished", durationMs: 11000, tokens: 220 });
  expect(work).toMatchObject({
    live: false,
    steps: [
      { kind: "reasoning" },
      { name: "shell", target: "sleep 6", status: "ok", durationMs: 6000 },
    ],
  });
  expect(steer).toMatchObject({ readAt: { source: "steer" } });
  expect(live).toMatchObject({ streaming: true, text: "stream" });
});

test("a running tool stays running until its result and is marked interrupted when the run ends", () => {
  seq = 0;
  const started = [
    event("run.started", 1, {}),
    event("tool.call", 2, { name: "shell", input: { command: "sleep 60" } }, "t1"),
  ];
  expect(
    buildConversation({ events: started, comments: [], live: [], hasTeam: true })[1],
  ).toMatchObject({
    live: true,
    steps: [{ status: "running" }],
  });
  const ended = [...started, event("run.ended", 3, { outcome: "stopped" })];
  expect(
    buildConversation({ events: ended, comments: [], live: [], hasTeam: true })[1],
  ).toMatchObject({
    live: false,
    steps: [{ status: "interrupted" }],
  });
});

test("unread comments stay out of the conversation until a run takes them", () => {
  expect(isUnread(comment("a", 1, "steer", "pending"), true)).toBe(true);
  expect(isUnread(comment("a", 1, "steer", "delivered"), true, at(0))).toBe(true);
  expect(isUnread(comment("a", 1, "steer", "delivered"), true)).toBe(false);
  expect(isUnread(comment("a", 1, "steer", "delivered"), true, at(2))).toBe(false);
  expect(isUnread(comment("a", 1, "queue", "delivered"), true, at(0))).toBe(false);
  expect(isUnread(comment("a", 1, "trigger", "delivered"), true)).toBe(false);
  expect(isUnread(comment("a", 1, "trigger", "pending"), false)).toBe(false);
  expect(isUnread(comment("a", 1, "steer", "converted"), true)).toBe(false);
  expect(stepTarget({ path: "src/a.ts" })).toBe("src/a.ts");
  expect(stepTarget({ n: 1 })).toBe('{"n":1}');
});

test("each permission decision is its own line, with what was asked when the event says it", () => {
  seq = 0;
  const events = [
    event("run.started", 1, { inputs: ["comment"] }),
    event("tool.call", 2, { name: "shell", input: { command: "ls" } }, "t1"),
    event("permission.requested", 3, { id: "p1", tool: "shell", input: { command: "ls" } }),
    event("permission.decided", 3, {
      id: "p1",
      decision: { decision: "allow" },
      decided_by: "rule",
      rule: "write_in_workspace",
    }),
    event("permission.decided", 3, { id: "p1", decision: { decision: "allow" } }),
    event("permission.decided", 4, {
      id: "p2",
      decision: { decision: "deny", message: "A person must approve this." },
      decided_by: "gate",
      approval_id: "apr_1",
      tool: "Bash",
      agent: "Researcher",
      target: { command: "curl https://example.com", cwd: "/work", truncated: true },
    }),
    event("permission.decided", 5, {
      id: "p3",
      decision: { decision: "allow" },
      decided_by: "mem_1",
      tool: "Edit",
      target: { paths: ["a.ts", "b.ts"] },
    }),
    event("tool.result", 6, { status: "ok", output: "a" }, "t1"),
    event("notice", 7, {
      level: "warning",
      code: "account_limited",
      text: "This worker's anthropic login for claude_code reached its limit, which lifts at 15:00.",
    }),
  ];
  const entries = buildConversation({ events, comments: [], live: [], hasTeam: true });
  const lines = entries.filter((entry) => entry.type === "permission");
  expect(lines).toEqual([
    expect.objectContaining({
      tool: "shell",
      target: "ls",
      allowed: true,
      decidedBy: "rule",
      rule: "write_in_workspace",
      agent: "sga_lead",
    }),
    expect.objectContaining({
      tool: "Bash",
      agentLabel: "Researcher",
      target: "curl https://example.com… (in /work)",
      allowed: false,
      decidedBy: "gate",
    }),
    expect.objectContaining({
      tool: "Edit",
      target: "a.ts, b.ts",
      allowed: true,
      decidedBy: "mem_1",
    }),
  ]);
  const work = entries.filter((entry) => entry.type === "work");
  expect(work).toHaveLength(1);
  expect(entries.at(-1)).toMatchObject({
    type: "notice",
    code: "account_limited",
    text: expect.stringContaining("reached its limit"),
  });
});

test("a file-writing tool call carries its changes, and a failed result keeps them", () => {
  seq = 0;
  const [work] = buildConversation({
    events: [
      event("run.started", 1, { inputs: [] }),
      event(
        "tool.call",
        2,
        {
          name: "Edit",
          input: { file_path: "/repo/a.ts", old_string: "one", new_string: "two" },
        },
        "t1",
      ),
      event("tool.result", 3, { status: "error", output: "no match" }, "t1"),
      event("tool.call", 4, { name: "shell", input: { command: "ls" } }, "t2"),
    ],
    comments: [],
    live: [],
    hasTeam: true,
  }).filter((entry) => entry.type === "work");
  if (work?.type !== "work") throw new Error("expected work");
  const [edit, shell] = work.steps;
  expect(edit?.changes).toMatchObject([{ path: "/repo/a.ts", kind: "edit" }]);
  expect(edit?.status).toBe("error");
  expect(edit?.target).toBe("/repo/a.ts");
  expect(shell?.changes).toBeUndefined();
  expect(shell?.target).toBe("ls");
});

test("the changes a result reports replace the ones read from the call, including a move", () => {
  seq = 0;
  const [work] = buildConversation({
    events: [
      event("run.started", 1, { inputs: [] }),
      event(
        "tool.call",
        2,
        { name: "edit", input: { input: "[/ws/a.ts#AB]\nPUT 2:\n+two" } },
        "t1",
      ),
      event(
        "tool.result",
        3,
        {
          status: "ok",
          changes: [
            {
              path: "/ws/a.ts",
              kind: "update",
              move_path: "/ws/b.ts",
              diff: "@@ -1,2 +1,2 @@\n one\n-old\n+two\n",
            },
          ],
        },
        "t1",
      ),
    ],
    comments: [],
    live: [],
    hasTeam: true,
  }).filter((entry) => entry.type === "work");
  if (work?.type !== "work") throw new Error("expected work");
  const [edit] = work.steps;
  expect(edit?.target).toBe("/ws/b.ts");
  expect(edit?.changes).toMatchObject([
    {
      path: "/ws/b.ts",
      from: "/ws/a.ts",
      kind: "rename",
      hunks: [
        {
          lines: [{ kind: "context" }, { kind: "del", text: "old" }, { kind: "add", text: "two" }],
        },
      ],
    },
  ]);
});

test("a compaction becomes its own line with the sizes the harness gave, and null where it gave none", () => {
  seq = 0;
  const entries = buildConversation({
    events: [
      event("run.started", 1, { inputs: [] }),
      event("compaction", 2, {
        trigger: "auto",
        tokens_before: 120000,
        tokens_after: 18000,
        summary: "The plan so far.",
      }),
      event("compaction", 3, {
        trigger: null,
        tokens_before: null,
        tokens_after: null,
        summary: null,
      }),
    ],
    comments: [],
    live: [],
    hasTeam: true,
  }).filter((entry) => entry.type === "compaction");
  expect(entries).toMatchObject([
    { trigger: "auto", tokensBefore: 120000, tokensAfter: 18000, summary: "The plan so far." },
    { trigger: null, tokensBefore: null, tokensAfter: null, summary: "" },
  ]);
});

test("US-20.4 each run counts the compactions that happened in it", () => {
  seq = 0;
  const runs = buildConversation({
    events: [
      event("run.started", 1, { inputs: [] }),
      event("compaction", 2, { trigger: "auto" }),
      event("compaction", 3, { trigger: "auto" }),
      event("run.started", 4, { inputs: [] }, "", "run_2"),
      event("compaction", 5, { trigger: "manual" }, "", "run_2"),
      event("run.started", 6, { inputs: [] }, "", "run_3"),
    ],
    comments: [],
    live: [],
    hasTeam: true,
  }).filter((entry) => entry.type === "run");
  expect(runs.map((run) => run.compactions)).toEqual([2, 1, 0]);
});

test("a run whose session could not be resumed is marked as a new session, and its notice stays in every agent's full session", () => {
  seq = 0;
  const entries = buildConversation({
    events: [
      event("run.started", 1, { inputs: ["comment"] }),
      event("message", 2, { text: "before the move", final: true }, "m1"),
      event("run.started", 3, { inputs: ["comment"] }, "", "run_2"),
      event(
        "notice",
        4,
        { level: "info", code: "session_reseeded", text: "the adapter failed: refused" },
        "",
        "run_2",
      ),
      event("notice", 5, { level: "info", code: "x", text: "another notice" }, "", "run_2"),
    ],
    comments: [],
    live: [],
    hasTeam: true,
  });
  expect(entries.flatMap((entry) => (entry.type === "run" ? [entry.newSession] : []))).toEqual([
    false,
    true,
  ]);
  const scout = filterSession(
    entries,
    { ...wholeSession, agent: "sga_scout" },
    (agent) => agent === "sga_scout",
  );
  expect(scout.map((entry) => (entry.type === "notice" ? entry.code : entry.type))).toEqual([
    "run",
    "run",
    "session_reseeded",
  ]);
});

test("US-13.3 the full session of one agent keeps its runs, messages, steps and compactions across runs", () => {
  seq = 0;
  const entries = buildConversation({
    events: [
      event("run.started", 1, { inputs: ["comment"] }),
      event("message", 2, { text: "lead speaks", final: false }, "m1"),
      {
        ...event("tool.call", 3, { name: "shell", input: { command: "ls" } }, "t1"),
        agent: "sga_scout",
      },
      { ...event("tool.result", 4, { output: "a.ts", status: "ok" }, "t1"), agent: "sga_scout" },
      event("tool.call", 5, { name: "read", input: { path: "b.ts" } }, "t2"),
      event("tool.result", 6, { output: "b", status: "ok" }, "t2"),
      { ...event("message", 7, { text: "scout reports", final: true }, "m2"), agent: "sga_scout" },
      event("notice", 8, { level: "info", code: "x", text: "a notice" }),
      event("run.started", 9, { inputs: ["comment"] }, "", "run_2"),
      { ...event("compaction", 10, { trigger: "auto" }, "", "run_2"), agent: "sga_scout" },
    ],
    comments: [comment("c1", 5, "steer", "delivered")],
    live: [],
    hasTeam: true,
  });
  const scout = (agent: string | null) => agent === "sga_scout";
  const session = filterSession(entries, { ...wholeSession, agent: "sga_scout" }, scout);
  expect(session.map((entry) => entry.type)).toEqual([
    "run",
    "work",
    "message",
    "run",
    "compaction",
  ]);
  const work = session.find((entry) => entry.type === "work");
  expect(work?.type === "work" && work.steps.map((step) => step.target)).toEqual(["ls"]);
  expect(filterSession(entries, wholeSession, scout)).toEqual(entries);
  expect(
    filterSession(entries, { ...wholeSession, steps: false }, scout).some(
      (entry) => entry.type === "work",
    ),
  ).toBe(false);
});
