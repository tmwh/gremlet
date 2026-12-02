// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { WorkerLogins } from "./worker-logins";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_test",
  credential: { kind: "cookie" },
  role: "admin",
};

const login = (harness: string, extra: object) => ({
  id: `acc_${harness}`,
  worker_id: "wkr_test",
  harness,
  state: "signed_in",
  acknowledged: true,
  blocked: null,
  official_client: true,
  limits: [],
  ...extra,
});

test("a login shows its share of the limit window, an unofficial client is at own risk, and an expired one says what runs use", async () => {
  vi.stubGlobal("fetch", async (input: Request) => {
    const { pathname } = new URL(input.url);
    if (pathname === "/v1/workers/logins")
      return Response.json({
        items: [
          login("claude_code", {
            provider: "anthropic",
            limits: [
              {
                window: "five_hour",
                used_fraction: 0.42,
                resets_at: "2026-12-01T16:40:00Z",
                observed_at: "2026-12-01T14:05:00Z",
                source: "status",
              },
            ],
          }),
          login("oh_my_pi", { provider: "anthropic", official_client: false }),
          login("codex", { state: "expired" }),
        ],
      });
    if (pathname === "/v1/organization/keys")
      return Response.json({
        items: [
          {
            id: "okey_test",
            harness: "codex",
            provider: "openai",
            created_at: "2026-11-24T10:00:00Z",
          },
        ],
      });
    return Response.json({ unofficial_client_logins: "allowed" });
  });
  const worker = {
    id: "wkr_test",
    name: "atlas",
    hostname: "atlas",
    status: "online",
    owner_member_id: null,
    revoked_at: null,
    harnesses: ["claude_code", "oh_my_pi", "codex"].map((harness) => ({ harness, versions: [] })),
  } as never;
  const router = createRouter({
    routeTree: createRootRoute({ component: () => <WorkerLogins worker={worker} /> }),
    history: createMemoryHistory({ initialEntries: ["/"] }),
  });
  await router.load();
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <RouterProvider router={router} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  const claude = within(await screen.findByRole("listitem", { name: "Claude Code" }));
  expect(claude.getByText(/^42% of the 5-hour window · resets .+ \(seen .+\)\.$/)).toBeTruthy();
  expect(claude.queryByText("At own risk")).toBeNull();
  const pi = within(screen.getByRole("listitem", { name: "oh-my-pi" }));
  expect(pi.getByText("At own risk").getAttribute("title")).toBe(
    "oh-my-pi is not this provider's official client.",
  );
  const codex = within(screen.getByRole("listitem", { name: "Codex CLI" }));
  expect(codex.getByText("Sign-in expired")).toBeTruthy();
  expect(
    await codex.findByText(
      "Codex CLI was signed in on atlas and no longer is. Until then runs use the organization's openai API key.",
    ),
  ).toBeTruthy();
});

test("on a container worker oh-my-pi's login is never used, so its row says what runs use and offers no sign-in", async () => {
  vi.stubGlobal("fetch", async (input: Request) => {
    const { pathname } = new URL(input.url);
    if (pathname === "/v1/workers/logins")
      return Response.json({
        items: [login("oh_my_pi", { provider: "anthropic", official_client: false })],
      });
    if (pathname === "/v1/organization/keys") return Response.json({ items: [] });
    return Response.json({ unofficial_client_logins: "allowed" });
  });
  const worker = {
    id: "wkr_test",
    name: "atlas",
    hostname: "atlas",
    status: "online",
    owner_member_id: null,
    revoked_at: null,
    container_runtime: true,
    harnesses: [{ harness: "oh_my_pi", versions: [] }],
  } as never;
  const router = createRouter({
    routeTree: createRootRoute({ component: () => <WorkerLogins worker={worker} /> }),
    history: createMemoryHistory({ initialEntries: ["/"] }),
  });
  await router.load();
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <RouterProvider router={router} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  const pi = within(await screen.findByRole("listitem", { name: "oh-my-pi" }));
  expect(
    await pi.findByText("Login not used here · runs wait for an organization key"),
  ).toBeTruthy();
  expect(
    pi.getByText(
      "atlas runs attempts in containers, and oh-my-pi's login is never used in one. Its runs here wait until the organization has a key for it.",
    ),
  ).toBeTruthy();
  expect(pi.queryByText("At own risk")).toBeNull();
  expect(pi.queryByRole("button", { name: "Sign in" })).toBeNull();
  expect(pi.queryByRole("button", { name: "Use this login" })).toBeNull();
  expect(pi.getByRole("link", { name: "Set the organization's key for oh-my-pi" })).toBeTruthy();
});
