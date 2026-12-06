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
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../api-session";
import type { Team } from "../company/queries";
import { Composer } from "./composer";

const team = {
  id: "tem_core",
  name: "Core team",
  project_id: "prj_shop",
  agents: [],
} as never as Team;

const issue = {
  id: "iss_1",
  key: "SHOP-1",
  title: "Ship it",
  assignee_team_id: team.id,
  project_id: "prj_shop",
  status: "in_progress",
} as never;

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("US-14.2 a message to a working team filed as a new issue carries a client key, the same one when it is sent again after a lost answer", async () => {
  const sent: { title: string; client_key: string }[] = [];
  const fetch = vi.fn(async (input: Request) => {
    const { pathname } = new URL(input.url);
    if (input.method === "POST" && pathname === "/v1/issues") {
      sent.push(await input.json());
      // The first answer is lost on the way back: the issue exists, and the page never hears.
      if (sent.length === 1) throw new TypeError("network error");
      return Response.json(
        { id: "iss_2", key: "SHOP-2", duplicate: sent.length === 2 },
        { status: 201 },
      );
    }
    return Response.json({ items: [] });
  });
  vi.stubGlobal("fetch", fetch);
  const root = createRootRoute();
  const composer = () => (
    <Composer
      issue={issue}
      team={team}
      status={{ kind: "working", since: "2026-12-06T10:00:00Z" }}
      leadName="Rivet"
      draftSeed={{ text: "", version: 0 }}
      onEditDone={() => {}}
      onNotice={() => {}}
    />
  );
  const router = createRouter({
    routeTree: root.addChildren([
      createRoute({ getParentRoute: () => root, path: "/issue", component: composer }),
      createRoute({ getParentRoute: () => root, path: "/issues", component: composer }),
    ]),
    history: createMemoryHistory({ initialEntries: ["/issue"] }),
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
  const box = () => screen.findByPlaceholderText("Steer Core team on SHOP-1");
  const file = async () => {
    fireEvent.click(await screen.findByRole("button", { name: "How this message is delivered" }));
    fireEvent.click(await screen.findByText("New issue for Core team"));
  };

  fireEvent.change(await box(), { target: { value: "Tidy the webhook retries" } });
  await file();
  expect(
    await screen.findByText("Could not open a new issue. Your message is still here."),
  ).toBeTruthy();
  await file();
  await waitFor(() => expect(router.state.location.pathname).toBe("/issues"));
  expect(router.state.location.search).toEqual({ issue: "SHOP-2" });
  expect(sent).toHaveLength(2);
  expect(sent[0]?.client_key).toMatch(/^[0-9a-f-]{36}$/);
  expect(sent[1]?.client_key).toBe(sent[0]?.client_key);

  fireEvent.change(await box(), { target: { value: "Rotate the signing key" } });
  await file();
  await waitFor(() => expect(sent).toHaveLength(3));
  expect(sent[2]?.title).toBe("Rotate the signing key");
  expect(sent[2]?.client_key).not.toBe(sent[0]?.client_key);
});
