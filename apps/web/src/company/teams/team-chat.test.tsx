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
import { ApiSessionContext } from "../../api-session";
import type { Team } from "../queries";
import { TeamChat } from "./team-chat";

const team = {
  id: "tem_core",
  name: "Core team",
  project_id: "prj_shop",
  agents: [],
} as never as Team;

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("US-14.2 a send to an idle team repeated after a lost answer carries the same client key, and a new message a new one", async () => {
  const sent: { title: string; client_key: string }[] = [];
  let answers = 0;
  const fetch = vi.fn(async (input: Request) => {
    const { pathname } = new URL(input.url);
    if (input.method === "POST" && pathname === "/v1/issues") {
      sent.push(await input.json());
      answers += 1;
      // The first answer is lost on the way back: the issue exists, and the page never hears.
      if (answers === 1) throw new TypeError("network error");
      return Response.json(
        { id: "iss_1", key: "SHOP-1", duplicate: answers === 2 },
        { status: 201 },
      );
    }
    if (pathname === `/v1/teams/${team.id}/queue`)
      return Response.json({ active_run: null, entries: [], holds: [] });
    return Response.json({ items: [] });
  });
  vi.stubGlobal("fetch", fetch);
  const root = createRootRoute();
  const chat = createRoute({
    getParentRoute: () => root,
    path: "/chat",
    component: () => <TeamChat team={team} />,
  });
  const issues = createRoute({
    getParentRoute: () => root,
    path: "/issues",
    component: () => <TeamChat team={team} />,
  });
  const router = createRouter({
    routeTree: root.addChildren([chat, issues]),
    history: createMemoryHistory({ initialEntries: ["/chat"] }),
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
  const box = await screen.findByPlaceholderText("Give Core team something to do");
  const send = () => {
    const button = screen.getAllByRole("button", { name: "New issue" }).at(-1);
    if (button) fireEvent.click(button);
  };

  fireEvent.change(box, { target: { value: "Tidy the webhook retries" } });
  send();
  expect(
    await screen.findByText("Could not open the issue. Your message is still here."),
  ).toBeTruthy();
  send();
  await waitFor(() => expect(router.state.location.pathname).toBe("/issues"));
  expect(router.state.location.search).toEqual({ issue: "SHOP-1" });
  expect(sent).toHaveLength(2);
  expect(sent[0]?.client_key).toMatch(/^[0-9a-f-]{36}$/);
  expect(sent[1]?.client_key).toBe(sent[0]?.client_key);

  fireEvent.change(await screen.findByPlaceholderText("Give Core team something to do"), {
    target: { value: "Another thing" },
  });
  send();
  await waitFor(() => expect(sent).toHaveLength(3));
  expect(sent[2]?.title).toBe("Another thing");
  expect(sent[2]?.client_key).not.toBe(sent[0]?.client_key);
});
