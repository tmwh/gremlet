// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../../api-session";
import { ApprovalsPage } from "./approvals-page";

vi.mock("@tanstack/react-router", () => ({
  Link: ({ children, search }: { children: ReactNode; search: { issue: string } }) => (
    <a href={`/issues?issue=${search.issue}`}>{children}</a>
  ),
}));
vi.mock("../../use-issue-list", () => ({ useIssue: () => ({ data: { key: "GRM-1" } }) }));
vi.mock("../../inbox/inbox-page", () => ({
  InboxItem: ({ request }: { request: { approval: { summary: string } } }) => (
    <div data-waiting-card>{request.approval.summary}</div>
  ),
}));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_test",
  credential: { kind: "cookie" },
  role: "owner",
};

const approval = (id: string, state: string, extra = {}) => ({
  id,
  issue_id: "iss_1",
  state,
  summary: `Call ${id}`,
  created_at: "2026-12-01T10:00:00Z",
  decided_at: null,
  decided_by_member_id: null,
  note: null,
  ...extra,
});

function show(items: unknown[]) {
  const reads: string[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const url = new URL(input.url);
    reads.push(url.pathname + url.search);
    if (url.pathname !== "/v1/approvals") return Response.json({ items: [] });
    const state = url.searchParams.get("state");
    return Response.json({
      items: items.filter((item) => !state || (item as { state: string }).state === state),
    });
  });
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <ApprovalsPage />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return reads;
}

test("shows what waits for a decision as cards, and what is decided as rows with who decided", async () => {
  const reads = show([
    approval("apr_3", "pending"),
    approval("apr_2", "rejected", {
      decided_by_member_id: "mem_test",
      decided_at: "2026-12-01T11:00:00Z",
      note: "Not on a Friday",
    }),
    approval("apr_1", "executed", { decided_by_member_id: "mem_other" }),
    approval("apr_0", "expired"),
  ]);
  expect((await screen.findByText("Call apr_3")).closest("[data-waiting-card]")).toBeTruthy();
  const rejected = document.querySelector("[data-approval=apr_2]") as HTMLElement;
  expect(rejected.getAttribute("data-approval-state")).toBe("rejected");
  expect(rejected.textContent).toContain("Rejected. The call never ran.");
  expect(rejected.textContent).toContain("You decided on");
  expect(rejected.textContent).toContain("Not on a Friday");
  expect(rejected.textContent).toContain("GRM-1");
  expect(document.querySelector("[data-approval=apr_1]")?.textContent).toContain(
    "Approved, and the call ran.",
  );
  expect(document.querySelector("[data-approval=apr_0]")?.textContent).toContain(
    "Nobody answered in time. The call never ran.",
  );
  expect(document.querySelector("[data-approval=apr_3]")).toBeNull();
  expect(reads).toContain("/v1/approvals?state=pending");
  expect(document.querySelector("[data-approvals-capped]")).toBeNull();
});

test("says so when nothing waits or was decided", async () => {
  show([]);
  expect(await screen.findByText("Nothing waits for a decision.")).toBeTruthy();
  expect(screen.getByText("Nothing has been decided yet.")).toBeTruthy();
});

test("says the list is the newest 200 when the platform returns that many", async () => {
  show(Array.from({ length: 200 }, (_, index) => approval(`apr_${index}`, "executed")));
  expect(await screen.findByText("Only the newest 200 approvals are listed.")).toBeTruthy();
});
