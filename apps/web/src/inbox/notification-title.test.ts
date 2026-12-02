import { setupI18n } from "@lingui/core";
import { expect, test } from "vitest";
import { notificationTitle } from "./notification-title";
import { kindLabels, type Notification, notificationKinds } from "./notifications-api";

const i18n = setupI18n({ locale: "en", messages: { en: {} } });
const card = (parts: Notification["parts"], title = "As the server wrote it") =>
  ({
    id: "ntf_1",
    kind: parts?.kind ?? "ask",
    title,
    parts,
    action_required: true,
    created_at: "2026-12-01T10:00:00Z",
    url: "/inbox",
    reference: { kind: "ask", id: "ask_1" },
  }) as Notification;
const budget = {
  id: "bdg_1",
  scope: "team",
  scope_name: "Core team",
  metric: "run_seconds",
  period: "week",
  limit: 72000,
} as const;

test("a title is worded from its parts, kind by kind", () => {
  const title = (parts: Notification["parts"]) => notificationTitle(card(parts), i18n);
  expect(title({ kind: "ask", ask: "question", prompt: "Which cache?" })).toBe(
    "Answer: Which cache?",
  );
  expect(title({ kind: "ask", ask: "secret", prompt: "The API key" })).toBe(
    "Provide a secret: The API key",
  );
  expect(title({ kind: "ask", ask: "manual_step", prompt: "Plug it in" })).toBe(
    "Do a step: Plug it in",
  );
  expect(title({ kind: "approval", summary: "Merge #12" })).toBe("Approve or deny: Merge #12");
  expect(title({ kind: "review_requested", deliverable: "The plan" })).toBe("Review: The plan");
  expect(title({ kind: "review_decided", decision: "approve", deliverable: "The plan" })).toBe(
    "Approved: The plan",
  );
  expect(
    title({ kind: "review_decided", decision: "request_changes", deliverable: "The plan" }),
  ).toBe("Changes requested: The plan");
  expect(title({ kind: "mention", comment: "Look here" })).toBe("Mentioned: Look here");
  expect(title({ kind: "run_failed", said: null })).toBe("A run failed");
  expect(title({ kind: "run_failed", said: "exit 1" })).toBe("A run failed: exit 1");
  expect(title({ kind: "run_needs_you", reason: "It is stuck" })).toBe(
    "A run needs you: It is stuck",
  );
  expect(title({ kind: "assignment_refused", reason: "disk_pressure" })).toBe(
    "A worker refused to start the run: The worker is short on disk space.",
  );
  expect(title({ kind: "budget_threshold", budget, threshold: 80, used: 57600 })).toBe(
    "Budget of Core team at 80% of its weekly run-time limit",
  );
  expect(title({ kind: "budget_exhausted", budget: { ...budget, scope_name: null } })).toBe(
    "Raise the budget of the organization: its weekly run-time limit is used up",
  );
  expect(title({ kind: "hold", reason: "no_progress" })).toContain("no progress");
});

test("a card raised before cards had parts keeps the server's title", () => {
  expect(notificationTitle(card(null, "Answer: an old one"), i18n)).toBe("Answer: an old one");
});

test("a stuck card names the issue that cannot run and why, has a word and a push rule", () => {
  expect(
    notificationTitle(
      card({
        kind: "stuck",
        issue: "ATL-7",
        cause: "no_worker",
        text: "No worker can run its team.",
      }),
      i18n,
    ),
  ).toBe("ATL-7 cannot run, and your issue waits on it: No worker can run its team.");
  expect(
    notificationTitle(card({ kind: "stuck", issue: null, cause: "no_worker", text: null }), i18n),
  ).toBe("An issue you cannot see cannot run, and your issue waits on it");
  expect(i18n._(kindLabels.stuck)).toBe("Stuck");
  expect([...notificationKinds].sort()).toEqual(Object.keys(kindLabels).sort());
});

test("ux 17.13 row 157: a card raised by a team leads its title with the team's name", () => {
  const approval = card({ kind: "approval", summary: "Merge #12" });
  expect(notificationTitle(approval, i18n, "Core team")).toBe(
    "Core team · Approve or deny: Merge #12",
  );
  expect(notificationTitle(approval, i18n)).toBe("Approve or deny: Merge #12");
  expect(notificationTitle(card(null, "Old title"), i18n, "Core team")).toBe(
    "Core team · Old title",
  );
});

test("an approval's title names the tool, not its whole call, and cuts a long summary at a word", () => {
  const title = (summary: string) => notificationTitle(card({ kind: "approval", summary }), i18n);
  expect(
    title(
      'shell {"command":"curl -sS https://partner.example.com/api/v2/webhooks/deliveries?status=failed&limit=100"}',
    ),
  ).toBe("Approve or deny: shell");
  expect(title("Post the notes on the issue\nwith the numbers")).toBe(
    "Approve or deny: Post the notes on the issue",
  );
  expect(title(`Post ${"the notes on the issue ".repeat(5)}`)).toBe(
    "Approve or deny: Post the notes on the issue the notes on the issue the notes on the issue the…",
  );
});
