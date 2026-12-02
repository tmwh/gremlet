import { expect, test } from "vitest";
import type { Notification } from "../inbox/notifications-api";
import { asIssueKey, attentionReport, maxAsks } from "./attention-report";

function card(id: string, over: Partial<Notification> = {}): Notification {
  return {
    id,
    kind: "ask",
    action_required: true,
    created_at: "2026-12-02T10:00:00Z",
    reference: { kind: "ask", id },
    title: `Question ${id}`,
    url: "/issues",
    issue: { id: `iss_${id}`, key: `WEB-${id}`, title: "An issue" },
    ...over,
  } as Notification;
}

test("only open asks about an issue are reported, newest first and capped", () => {
  const cards = [
    card("1"),
    card("2", { resolved_at: "2026-12-02T11:00:00Z" }),
    card("3", { issue: null }),
    card("4", { action_required: false }),
    ...["5", "6", "7", "8", "9"].map((id) => card(id)),
  ];
  const report = attentionReport(cards, 9, 2);
  expect(report.asks.map((ask) => ask.key)).toEqual(["WEB-1", "WEB-5", "WEB-6", "WEB-7", "WEB-8"]);
  expect(report.asks).toHaveLength(maxAsks);
  expect(report.asks[0]).toEqual({ id: "1", key: "WEB-1", title: "Question 1" });
  expect(report.count).toBe(9);
  expect(report.working).toBe(2);
});

test("only an issue key is accepted from the shell", () => {
  expect(asIssueKey("WEB-12")).toBe("WEB-12");
  for (const bad of ["web-12", "WEB-", "../x", "WEB-1\n", "WEB-12?x=1", 12, null, undefined]) {
    expect(asIssueKey(bad)).toBeUndefined();
  }
});
