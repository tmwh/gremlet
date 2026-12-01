// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { Requests } from "./request-cards";
import type { Approval } from "./requests";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_test",
  credential: { kind: "cookie" },
  role: "member",
};

const approval = (gate: Approval["gate"], summary: string): Approval => ({
  id: "apr_test",
  issue_id: "iss_test",
  run_id: "run_test",
  requested_by_team_id: "team_test",
  requested_by_agent: "lead",
  gate,
  operation: "pull_request.merge",
  arguments: { pull_request: 31, into: "master" },
  arguments_hash: "hash",
  summary,
  state: "pending",
  expires_at: "2999-01-01T00:00:00Z",
  decidable_by_member_id: "mem_test",
  can_decide: true,
  created_at: "2026-12-01T10:00:00Z",
});

function show(request: Approval) {
  const fetcher = vi.fn(async (_: Request) => Response.json({ ...request, state: "executed" }));
  vi.stubGlobal("fetch", fetcher);
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <Requests
            issueId="iss_test"
            requests={[{ type: "approval", approval: request }]}
            teamName="Core team"
            agentName={() => "Rivet"}
            memberName={() => "Mira"}
          />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return { fetcher, card: within(screen.getByRole("article")) };
}

test("approving an irreversible gated operation needs a second press on the action in words", async () => {
  const { fetcher, card } = show(approval("merge", "Merge gremlet#31 into master"));
  fireEvent.change(card.getByPlaceholderText("Add a note for the team (optional)"), {
    target: { value: "Checks are green" },
  });
  fireEvent.click(card.getByRole("button", { name: "Approve" }));
  expect(fetcher).not.toHaveBeenCalled();
  expect(card.queryByRole("button", { name: "Approve" })).toBeNull();
  expect(
    card.getByText("This cannot be undone. Press the action again to approve it."),
  ).toBeTruthy();

  fireEvent.click(card.getByRole("button", { name: "Cancel" }));
  expect(fetcher).not.toHaveBeenCalled();
  fireEvent.click(card.getByRole("button", { name: "Approve" }));
  fireEvent.click(card.getByRole("button", { name: "Merge gremlet#31 into master" }));

  await waitFor(() => expect(fetcher).toHaveBeenCalledTimes(1));
  const [request] = fetcher.mock.calls[0] ?? [];
  expect(request?.url).toBe(`${session.origin}/v1/approvals/apr_test/decide`);
  expect(await request?.json()).toEqual({ decision: "approve", note: "Checks are green" });
});

test("an approval the team asked for itself runs on the first press, and Deny never asks twice", async () => {
  const { fetcher, card } = show(approval(null, "Post the plan on the issue"));
  fireEvent.click(card.getByRole("button", { name: "Approve" }));
  await waitFor(() => expect(fetcher).toHaveBeenCalledTimes(1));
  expect(await fetcher.mock.calls[0]?.[0].json()).toEqual({ decision: "approve" });
  cleanup();

  const denied = show(approval("deploy", "Deploy the API to production"));
  fireEvent.click(denied.card.getByRole("button", { name: "Deny" }));
  await waitFor(() => expect(denied.fetcher).toHaveBeenCalledTimes(1));
  expect(await denied.fetcher.mock.calls[0]?.[0].json()).toEqual({ decision: "reject" });
});

test("every irreversible gate, a hire included, asks for the second press", async () => {
  for (const gate of [
    "hire",
    "merge",
    "publish",
    "deploy",
    "delete",
    "external_message",
    "spend",
  ] as const) {
    const { fetcher, card } = show(approval(gate, `Do the ${gate}`));
    fireEvent.click(card.getByRole("button", { name: "Approve" }));
    expect(card.getByRole("button", { name: `Do the ${gate}` })).toBeTruthy();
    expect(fetcher).not.toHaveBeenCalled();
    cleanup();
  }
  const { fetcher, card } = show(approval("permission_change", "Grant the team repo access"));
  fireEvent.click(card.getByRole("button", { name: "Approve" }));
  await waitFor(() => expect(fetcher).toHaveBeenCalledTimes(1));
});
