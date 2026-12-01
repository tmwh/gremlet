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
  ...patch,
});
const ask = (id: string, issueId: string) =>
  ({ type: "ask", ask: { id, issue_id: issueId } }) as unknown as Request;
const approval = (id: string, issueId: string) =>
  ({ type: "approval", approval: { id, issue_id: issueId } }) as unknown as Request;

test("a card draws a request's controls only when exactly one open request of its kind fits its issue", () => {
  const one = ask("ask_1", "iss_1");
  expect(matchRequest(card(), [one, approval("apr_1", "iss_1"), ask("ask_2", "iss_2")])).toBe(one);
  expect(matchRequest(card(), [one, ask("ask_3", "iss_1")])).toBeUndefined();
  expect(matchRequest(card(), [])).toBeUndefined();
  expect(matchRequest(card({ kind: "approval" }), [one])).toBeUndefined();
  expect(matchRequest(card({ kind: "approval" }), [approval("apr_1", "iss_1")])).toMatchObject({
    type: "approval",
  });
});

test("a settled card, a card with no issue, and a kind with no request card offer no controls", () => {
  const requests = [ask("ask_1", "iss_1")];
  expect(matchRequest(card({ resolved_at: "2026-12-01T10:05:00Z" }), requests)).toBeUndefined();
  expect(matchRequest(card({ issue: null }), requests)).toBeUndefined();
  for (const kind of ["review_requested", "run_failed", "hold", "mention"] as const) {
    expect(matchRequest(card({ kind }), requests)).toBeUndefined();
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
