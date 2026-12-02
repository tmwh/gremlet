// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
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

function show(
  items: unknown[] | ((params: URLSearchParams) => { items: unknown[]; next_cursor?: string }),
) {
  const reads: string[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const url = new URL(input.url);
    reads.push(url.pathname + url.search);
    if (url.pathname === "/v1/teams") {
      return Response.json({
        items: [
          {
            id: "team_1",
            name: "Engineering",
            key: "GRM/engineering",
            agents: [
              { id: "agt_1", handle: "lead", name: "Rivet" },
              { id: "agt_2", handle: "build", name: "Bolt" },
            ],
          },
          {
            id: "team_2",
            name: "Design",
            key: "GRM/design",
            agents: [{ id: "agt_3", handle: "lead", name: "Pip" }],
          },
        ],
      });
    }
    if (url.pathname !== "/v1/approvals") return Response.json({ items: [] });
    return Response.json(typeof items === "function" ? items(url.searchParams) : { items });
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
  expect(reads.filter((url) => url.startsWith("/v1/approvals"))).toEqual(["/v1/approvals"]);
});

test("says so when nothing waits or was decided", async () => {
  show([]);
  expect(await screen.findByText("Nothing waits for a decision.")).toBeTruthy();
  expect(screen.getByText("Nothing has been decided yet.")).toBeTruthy();
});

test("appends the next page and starts over when team and requester filters change", async () => {
  const reads = show((query) => {
    if (query.get("team_id") === "team_2") return { items: [approval("design", "pending")] };
    if (query.has("team_id")) {
      return { items: [approval("filtered", "rejected")], next_cursor: "filtered-next" };
    }
    if (query.has("cursor")) return { items: [approval("older", "executed")] };
    return { items: [approval("first", "pending")], next_cursor: "unfiltered-next" };
  });
  expect(await screen.findByText("Call first")).toBeTruthy();
  expect(screen.queryByRole("combobox", { name: "Requester" })).toBeNull();
  expect(screen.queryByText("Nothing has been decided yet.")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Load more" }));
  expect(await screen.findByText("Call older")).toBeTruthy();
  expect(screen.getByText("Call first")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Load more" })).toBeNull();

  await screen.findByRole("option", { name: "Engineering (GRM/engineering)" });
  expect(reads).toContain("/v1/teams?include_archived=true");
  const team = screen.getByRole("combobox", { name: "Requesting team" });
  fireEvent.change(team, {
    target: { value: "team_1" },
  });
  const requester = screen.getByRole<HTMLSelectElement>("combobox", { name: "Requester" });
  expect([...requester.options].map((option) => option.text)).toEqual(["Anyone", "Rivet", "Bolt"]);
  fireEvent.change(requester, { target: { value: "lead" } });
  fireEvent.click(screen.getByRole("button", { name: "Apply filters" }));
  expect(await screen.findByText("Call filtered")).toBeTruthy();
  expect(screen.queryByText("Call older")).toBeNull();
  expect(screen.queryByText("Call first")).toBeNull();
  fireEvent.change(team, { target: { value: "team_2" } });
  const nextRequester = screen.getByRole<HTMLSelectElement>("combobox", { name: "Requester" });
  expect([...nextRequester.options].map((option) => option.text)).toEqual(["Anyone", "Pip"]);
  expect(nextRequester.value).toBe("");
  fireEvent.click(screen.getByRole("button", { name: "Apply filters" }));
  expect(await screen.findByText("Call design")).toBeTruthy();
  fireEvent.change(team, { target: { value: "" } });
  expect(screen.queryByRole("combobox", { name: "Requester" })).toBeNull();
  expect(reads.filter((url) => url.startsWith("/v1/approvals"))).toEqual([
    "/v1/approvals",
    "/v1/approvals?cursor=unfiltered-next",
    "/v1/approvals?team_id=team_1&requester=lead",
    "/v1/approvals?team_id=team_2",
  ]);
});
