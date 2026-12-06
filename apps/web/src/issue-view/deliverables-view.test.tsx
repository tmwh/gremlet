// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { awaitingReview, DeliverablesView } from "./deliverables-view";
import type { Deliverable } from "./queries";

afterEach(cleanup);

const i18n = setupI18n({ locale: "en", messages: { en: {} } });

const item = (extra: Partial<Deliverable>): Deliverable => ({
  id: "dlv_1",
  issue_id: "iss_1",
  kind: "link",
  title: "The plan",
  state: "submitted",
  url: "https://example.com/plan",
  created_at: "2026-12-01T10:00:00Z",
  updated_at: "2026-12-01T10:00:00Z",
  ...extra,
});

const show = (
  items: Deliverable[],
  review: (
    id: string,
    decision: "approve" | "request_changes",
    body: string,
  ) => Promise<string | undefined> = async () => undefined,
) =>
  render(
    <I18nProvider i18n={i18n}>
      <DeliverablesView items={items} review={review} />
    </I18nProvider>,
  );

test("an issue with nothing submitted says so", () => {
  show([]);
  expect(screen.getByText(/Nothing has been submitted for review/)).toBeTruthy();
});

test("each kind shows what identifies it, with its state and latest review", () => {
  show([
    item({
      id: "dlv_pr",
      kind: "pull_request",
      title: "Add retries",
      state: "changes_requested",
      pull_request: {
        id: "pr_1",
        number: 12,
        state: "open",
        head_sha: "abcdef1234567",
        url: "https://github.com/acme/app/pull/12",
      },
      latest_review: {
        id: "dlr_1",
        deliverable_id: "dlv_pr",
        reviewer_member_id: "mem_1",
        decision: "request_changes",
        body: "Cover the retry limit too.",
        created_at: "2026-12-01T11:00:00Z",
      },
    }),
    item({
      id: "dlv_branch",
      kind: "branch",
      title: "The branch",
      branch: "gremlet/grm-1",
      head_sha: "1234567abcdef",
    }),
    item({
      id: "dlv_doc",
      kind: "document",
      title: "The doc",
      path: "docs/plan.md",
      state: "approved",
    }),
  ]);
  const pull = document.querySelector('[data-deliverable="dlv_pr"]');
  expect(pull?.textContent).toContain("#12");
  expect(pull?.textContent).toContain("abcdef1");
  expect(pull?.querySelector('a[href="https://github.com/acme/app/pull/12"]')).toBeTruthy();
  expect(pull?.querySelector("[data-latest-review]")?.textContent).toContain(
    "Cover the retry limit too.",
  );
  expect(pull?.textContent).toContain("Changes requested");
  expect(document.querySelector('[data-deliverable="dlv_branch"]')?.textContent).toContain(
    "gremlet/grm-1",
  );
  expect(document.querySelector('[data-deliverable="dlv_doc"]')?.textContent).toContain(
    "docs/plan.md",
  );
  expect(document.querySelector('[data-deliverable="dlv_doc"] [data-review-form]')).toBeNull();
});

test("a record of an external action says what was done, where, and when, and is reviewed like any other", () => {
  show([
    item({
      id: "dlv_act",
      kind: "external_action",
      title: "Posted the release announcement",
      note: "In the community channel, once the deploy was green.",
      url: "https://community.example.com/posts/7",
      action_at: "2026-12-06T13:02:00Z",
      created_at: "2026-12-06T13:10:00Z",
    }),
  ]);
  const record = document.querySelector('[data-deliverable="dlv_act"]');
  expect(record?.textContent).toContain("External action");
  expect(record?.textContent).toContain("Posted the release announcement");
  expect(record?.textContent).toContain("In the community channel");
  expect(
    record?.querySelector("[data-action-at] time[datetime='2026-12-06T13:02:00Z']"),
  ).toBeTruthy();
  expect(record?.querySelector('a[href="https://community.example.com/posts/7"]')).toBeTruthy();
  expect(record?.querySelector("[data-review-form]")).toBeTruthy();
});

test("only a deliverable waiting for review has the review form, and asking for changes needs a comment", async () => {
  const review = vi.fn(async () => undefined);
  show([item({})], review);
  const ask = screen.getByRole("button", { name: "Request changes" });
  expect((ask as HTMLButtonElement).disabled).toBe(true);
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "Cover the retry limit." } });
  expect((ask as HTMLButtonElement).disabled).toBe(false);
  fireEvent.click(ask);
  await waitFor(() =>
    expect(review).toHaveBeenCalledWith("dlv_1", "request_changes", "Cover the retry limit."),
  );
  fireEvent.click(screen.getByRole("button", { name: "Approve" }));
  await waitFor(() => expect(review).toHaveBeenCalledWith("dlv_1", "approve", ""));
});

test("a refusal from the platform is shown and keeps the comment", async () => {
  show([item({})], async () => "Only people can review.");
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "No." } });
  fireEvent.click(screen.getByRole("button", { name: "Approve" }));
  expect((await screen.findByRole("alert")).textContent).toBe("Only people can review.");
  expect((screen.getByRole("textbox") as HTMLTextAreaElement).value).toBe("No.");
});

test("only http and https addresses are followed", () => {
  show([item({ kind: "link", url: "javascript:alert(1)" })]);
  expect(document.querySelector("a")).toBeNull();
  expect(screen.getByText("javascript:alert(1)")).toBeTruthy();
});

test("the count of deliverables waiting for review ignores the rest", () => {
  expect(
    awaitingReview([
      item({}),
      item({ id: "b", state: "approved" }),
      item({ id: "c", state: "withdrawn" }),
    ]),
  ).toHaveLength(1);
});

test("a card says a later one of the same file was submitted, and a waiting one can be withdrawn", async () => {
  const withdraw = vi.fn(async () => undefined);
  render(
    <I18nProvider i18n={i18n}>
      <DeliverablesView
        items={[
          item({
            id: "dlv_new",
            kind: "document",
            path: "a.md",
            created_at: "2026-12-01T12:00:00Z",
          }),
          item({ id: "dlv_old", kind: "document", path: "a.md" }),
        ]}
        review={async () => undefined}
        withdraw={withdraw}
      />
    </I18nProvider>,
  );
  const old = document.querySelector('[data-deliverable="dlv_old"]') as HTMLElement;
  expect(old.querySelector("[data-later]")).not.toBeNull();
  expect(
    (document.querySelector('[data-deliverable="dlv_new"]') as HTMLElement).querySelector(
      "[data-later]",
    ),
  ).toBeNull();
  fireEvent.click(old.querySelector("[data-withdraw]") as HTMLElement);
  expect(withdraw).toHaveBeenCalledWith("dlv_old");
});
