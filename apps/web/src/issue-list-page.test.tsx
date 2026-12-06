// @vitest-environment jsdom
import type { components } from "@gremlet/api-client";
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
import { type ApiSession, ApiSessionContext } from "./api-session";
import { IssueListPage } from "./issue-list-page";
import { messages } from "./locales/en/messages.po";

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_00000000000000000000000000000001",
  memberId: "mem_00000000000000000000000000000001",
  credential: { kind: "cookie" },
};

const issue = {
  id: "iss_00000000000000000000000000000001",
  key: "OPS-1",
  number: 1,
  project_id: "prj_00000000000000000000000000000001",
  title: "First issue",
  description: "",
  status: "todo",
  status_type: "open",
  priority: "none",
  labels: [],
  relations: [],
  responsible_member_id: session.memberId,
  unread_comments: 0,
  unread_mentions: 0,
  needs_recovery: false,
  created_at: "2026-11-30T00:00:00Z",
  updated_at: "2026-11-30T00:00:00Z",
} satisfies components["schemas"]["Issue"];

async function showIssues(fetcher: typeof fetch) {
  vi.stubGlobal("fetch", (input: RequestInfo | URL, init?: RequestInit) => {
    const { pathname } = new URL(input instanceof Request ? input.url : String(input));
    if (
      pathname === "/v1/projects" ||
      pathname === "/v1/teams" ||
      pathname === "/v1/leftovers" ||
      pathname === "/v1/recoveries"
    ) {
      return Promise.resolve(Response.json({ items: [], next_cursor: null }));
    }
    return fetcher(input, init);
  });
  const root = createRootRoute();
  const route = createRoute({
    getParentRoute: () => root,
    path: "/issues",
    component: IssueListPage,
  });
  const router = createRouter({
    routeTree: root.addChildren([route]),
    history: createMemoryHistory({ initialEntries: ["/issues"] }),
  });
  await router.load();
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: messages } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <RouterProvider router={router} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("the loading state gives way to the real empty state", async () => {
  let finish!: (response: Response) => void;
  const fetcher = vi.fn<typeof fetch>().mockImplementation(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  await showIssues(fetcher);
  expect(screen.getByRole("status").textContent).toBe("Loading issues");
  await waitFor(() => expect(fetcher).toHaveBeenCalledOnce());
  finish(Response.json({ items: [], next_cursor: null }));
  expect(await screen.findByRole("heading", { name: "No issues yet" })).toBeTruthy();
  expect(screen.queryByRole("status")).toBeNull();
});

test("an API problem shows a retry without exposing its details", async () => {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(Response.json({ detail: "Internal fixture detail" }, { status: 503 }))
    .mockResolvedValueOnce(Response.json({ items: [issue], next_cursor: null }));
  await showIssues(fetcher);
  expect((await screen.findByRole("alert")).textContent).toBe("Could not load issues.");
  expect(screen.queryByText("Internal fixture detail")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(await screen.findByRole("cell", { name: "First issue" })).toBeTruthy();
  expect(fetcher).toHaveBeenCalledTimes(2);
});

test("the list appends a server cursor page and preserves the first page", async () => {
  const fetcher = vi.fn<typeof fetch>().mockImplementation(async (input) => {
    const url = new URL(input instanceof Request ? input.url : String(input));
    expect(url.pathname).toBe("/v1/issues");
    if (url.searchParams.get("cursor") === "older-page") {
      return Response.json({
        items: [
          {
            ...issue,
            id: "iss_00000000000000000000000000000002",
            key: "OPS-2",
            title: "Older issue",
          },
        ],
        next_cursor: null,
      });
    }
    return Response.json({ items: [issue], next_cursor: "older-page" });
  });
  await showIssues(fetcher);
  expect(await screen.findByRole("cell", { name: "First issue" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Load more" }));
  expect(await screen.findByRole("cell", { name: "Older issue" })).toBeTruthy();
  expect(screen.getByRole("cell", { name: "First issue" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Load more" })).toBeNull();
  expect(fetcher).toHaveBeenCalledTimes(2);
});

test("an issue with unread comments and mentions shows how many of each", async () => {
  await showIssues(() =>
    Promise.resolve(
      Response.json({
        items: [{ ...issue, unread_comments: 2, unread_mentions: 1 }],
        next_cursor: null,
      }),
    ),
  );
  expect(await screen.findByText("2 unread comments")).toBeTruthy();
  expect(screen.getByText("1 unread mention")).toBeTruthy();
});
