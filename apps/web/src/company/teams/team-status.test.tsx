// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../../api-session";
import type { Team } from "../queries";
import { TeamStatus } from "./team-status";

const team = { id: "tem_delivery", target_worker_id: null } as Team;
const at = "2026-12-02T16:00:00Z";

type Credential = {
  harness: string;
  worker: { id: string; name: string | null } | null;
  credential: { kind: string; provider: string } | null;
  limited_until: string | null;
  blocked: string | null;
};

async function showHeader(answer: Credential) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: Request) => {
      const { pathname } = new URL(input.url);
      switch (pathname) {
        case "/v1/runs":
          return Response.json({
            items: [{ id: "run_1", issue_id: "iss_1", attempt: 1, state: "ended" }],
          });
        case "/v1/issues/iss_1/session":
          return Response.json({
            runs: [{ id: "run_1", attempts: [{ worker_id: "wkr_1", account_id: "acct_1" }] }],
          });
        case "/v1/usage":
          return Response.json({ items: [{ duration_ms: 120_000 }] });
        case "/v1/workers":
          return Response.json({ items: [{ id: "wkr_1", name: "Atlas" }] });
        case "/v1/budgets":
          return Response.json({ items: [] });
        case `/v1/teams/${team.id}/credential`:
          return Response.json({ team_id: team.id, ...answer });
        default:
          return new Response(null, { status: 404 });
      }
    }),
  );
  const root = createRootRoute();
  const page = createRoute({
    getParentRoute: () => root,
    path: "/teams/$teamId",
    component: () => <TeamStatus team={team} pool="Any worker" />,
  });
  const workerRoute = createRoute({ getParentRoute: () => root, path: "/workers/$workerId" });
  const usageRoute = createRoute({ getParentRoute: () => root, path: "/usage" });
  const router = createRouter({
    routeTree: root.addChildren([page, workerRoute, usageRoute]),
    history: createMemoryHistory({ initialEntries: [`/teams/${team.id}`] }),
  });
  await router.load();
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider
          value={{
            origin: window.location.origin,
            organizationId: "org_test",
            memberId: "mem_test",
            credential: { kind: "cookie" },
          }}
        >
          <RouterProvider router={router} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return screen.findByRole("region", { name: "Where the team runs" });
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("US-13.5 names the sign-in the next run would pay with, on the worker it lands on", async () => {
  const where = await showHeader({
    harness: "codex",
    worker: { id: "wkr_1", name: "Atlas" },
    credential: { kind: "login", provider: "openai" },
    limited_until: null,
    blocked: null,
  });
  const chip = await screen.findByRole("link", { name: /^Next run: Codex CLI · OpenAI$/ });
  expect(within(where).getByRole("link", { name: /Next run/ })).toBe(chip);
  expect(chip.getAttribute("href")).toBe("/workers/wkr_1");
  expect(chip.getAttribute("title")).toBe("The sign-in its next run would pay with, on Atlas.");
});

test("US-13.5 names the organization key when the key is what pays", async () => {
  await showHeader({
    harness: "codex",
    worker: { id: "wkr_1", name: "Atlas" },
    credential: { kind: "organization_key", provider: "openai" },
    limited_until: null,
    blocked: null,
  });
  expect(
    await screen.findByText(
      (_, node) => node?.textContent === "Next run: Codex CLI · OpenAI: Organization key",
    ),
  ).toBeTruthy();
});

test("US-13.5 keeps a limited login the credential named and says when it frees up", async () => {
  await showHeader({
    harness: "codex",
    worker: { id: "wkr_1", name: "Atlas" },
    credential: { kind: "login", provider: "openai" },
    limited_until: at,
    blocked: "account_limited",
  });
  const chip = await screen.findByRole("link", {
    name: /Next run: Codex CLI · OpenAI, limited until/,
  });
  expect(chip.textContent).toContain("2026");
  expect(chip.getAttribute("href")).toBe("/workers/wkr_1");
});

test("US-13.5 says the next run waits, and why, when no credential would serve it", async () => {
  await showHeader({
    harness: "codex",
    worker: null,
    credential: null,
    limited_until: null,
    blocked: "account_missing",
  });
  expect(await screen.findByText("Next run waits: No eligible account")).toBeTruthy();
  expect(screen.queryByRole("link", { name: /Next run/ })).toBeNull();
});

test("US-13.5 says no worker would take the next run when none is eligible", async () => {
  await showHeader({
    harness: "codex",
    worker: null,
    credential: null,
    limited_until: null,
    blocked: "no_worker",
  });
  expect(await screen.findByText("Next run waits: No eligible worker")).toBeTruthy();
});
