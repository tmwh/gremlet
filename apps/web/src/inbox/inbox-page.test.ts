import { expect, test } from "vitest";
import type { Request } from "../issue-view/requests";
import { matchRequest, validateInboxSearch } from "./inbox-page";
import { type Notification, needsYou, notificationKinds } from "./notifications-api";

const issue = { id: "iss_1", key: "SHOP-1", title: "Pick the cache" };
const card = (patch: Partial<Notification> = {}): Notification => ({
  id: "ntf_1",
  kind: "ask",
  title: "Answer: which cache?",
  action_required: true,
  created_at: "2026-12-01T10:00:00Z",
  url: "/issues?issue=SHOP-1",
  issue,
  excerpt: null,
  read_at: null,
  resolved_at: null,
  reference: { kind: "ask", id: "ask_1" },
  team_id: null,
  parts: null,
  ...patch,
});
const ask = (id: string, issueId: string) =>
  ({ type: "ask", ask: { id, issue_id: issueId } }) as unknown as Request;
const approval = (id: string, issueId: string) =>
  ({ type: "approval", approval: { id, issue_id: issueId } }) as unknown as Request;

test("a card draws the controls of the request its reference names, while it needs the member", () => {
  const one = ask("ask_1", "iss_1");
  const other = ask("ask_2", "iss_1");
  expect(matchRequest(card(), [other, one, approval("apr_1", "iss_1")])).toBe(one);
  expect(matchRequest(card(), [other])).toBeUndefined();
  expect(
    matchRequest(card({ kind: "approval", reference: { kind: "approval", id: "apr_1" } }), [
      one,
      approval("apr_1", "iss_1"),
    ]),
  ).toMatchObject({ type: "approval" });
  expect(
    matchRequest(card({ reference: { kind: "approval", id: "ask_1" } }), [one]),
  ).toBeUndefined();
});

test("a settled card and a card about something else offer no request's controls", () => {
  const requests = [ask("ask_1", "iss_1")];
  expect(matchRequest(card({ resolved_at: "2026-12-01T10:05:00Z" }), requests)).toBeUndefined();
  for (const kind of ["run", "hold", "deliverable", "comment"] as const) {
    expect(matchRequest(card({ reference: { kind, id: "ask_1" } }), requests)).toBeUndefined();
  }
});

test("Needs you holds what asks to act and is not settled, read or not", () => {
  expect(needsYou(card())).toBe(true);
  expect(needsYou(card({ read_at: "2026-12-01T10:01:00Z" }))).toBe(true);
  expect(needsYou(card({ resolved_at: "2026-12-01T10:05:00Z" }))).toBe(false);
  expect(needsYou(card({ kind: "mention", action_required: false }))).toBe(false);
});

test("every kind has one push rule row", () => {
  expect([...notificationKinds].sort()).toEqual(
    [
      "ask",
      "approval",
      "review_requested",
      "review_decided",
      "mention",
      "run_failed",
      "run_needs_you",
      "assignment_refused",
      "budget_threshold",
      "budget_exhausted",
      "hold",
      "stuck",
    ].sort(),
  );
});

test("the inbox's address keeps only the tab and the unread switch it knows", () => {
  expect(validateInboxSearch({})).toEqual({});
  expect(validateInboxSearch({ tab: "updates", unread: "true" })).toEqual({
    tab: "updates",
    unread: true,
  });
  expect(validateInboxSearch({ tab: "elsewhere", unread: "yes" })).toEqual({});
});
