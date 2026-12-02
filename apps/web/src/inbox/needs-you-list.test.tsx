// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { type InfiniteData, QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { NeedsYouList } from "./inbox-page";
import type { Notification, NotificationPage } from "./notifications-api";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_me",
  credential: { kind: "cookie" },
  role: "owner",
};

const card = (id: string, title: string): Notification => ({
  id,
  kind: "ask",
  title,
  action_required: true,
  created_at: "2026-12-01T10:00:00Z",
  url: "/issues?issue=SHOP-1",
  issue: { id: "iss_1", key: "SHOP-1", title: "Pick the cache" },
  excerpt: null,
  read_at: null,
  resolved_at: null,
  reference: { kind: "ask", id: `ask_${id}` },
  team_id: null,
  parts: null,
});

async function show(pending: Notification[]) {
  const listed = { items: pending };
  vi.stubGlobal("fetch", async (input: Request) => {
    const url = new URL(input.url);
    if (
      url.pathname === "/v1/notifications" &&
      url.searchParams.get("filter") === "action_required"
    )
      return Response.json({ items: listed.items, next_cursor: null });
    return Response.json({ items: [], next_cursor: null });
  });
  const client = new QueryClient();
  const router = createRouter({
    routeTree: createRootRoute({ component: NeedsYouList }),
    history: createMemoryHistory({ initialEntries: ["/"] }),
  });
  await router.load();
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={client}>
        <ApiSessionContext.Provider value={session}>
          <RouterProvider router={router} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return { client, listed };
}

// What the change feed does when a card is settled: the card is written into the cached lists.
function settle(client: QueryClient, settled: Notification) {
  client.setQueriesData<InfiniteData<NotificationPage>>(
    {
      predicate: ({ queryKey }) => queryKey.includes("notifications") && queryKey.includes("list"),
    },
    (data) =>
      data && {
        ...data,
        pages: data.pages.map((page) => ({
          ...page,
          items: page.items.map((item) => (item.id === settled.id ? settled : item)),
        })),
      },
  );
}

test("a card settled while the reader looks stays in its place, folded, after the list is loaded again", async () => {
  const first = card("ntf_3", "Answer: which cache?");
  const second = card("ntf_2", "Approve the deploy");
  const third = card("ntf_1", "Budget used up");
  const { client, listed } = await show([first, second, third]);
  await screen.findByRole("article", { name: "Approve the deploy" });

  settle(client, {
    ...second,
    resolved_at: "2026-12-01T10:05:00Z",
    resolved_by_member_id: "mem_me",
  });
  const folded = () => document.querySelector("[data-settled]");
  await waitFor(() => expect(folded()?.textContent).toContain("It no longer needs you."));

  listed.items = [first, third];
  await client.refetchQueries();
  const titles = () =>
    Array.from(document.querySelectorAll("article")).map((article) =>
      article.getAttribute("aria-label"),
    );
  await waitFor(() => expect(client.isFetching()).toBe(0));
  expect(titles()).toEqual(["Answer: which cache?", "Approve the deploy", "Budget used up"]);
  expect(folded()?.textContent).toContain("It no longer needs you.");
  expect(folded()?.getAttribute("aria-label")).toBe("Approve the deploy");
});
