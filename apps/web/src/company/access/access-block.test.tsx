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
import { AccessBlock } from "./access-block";

const project = { kind: "project", id: "prj_field" } as const;
const given = "2026-12-02T10:00:00Z";

const grants = (
  over: Partial<{ items: unknown[]; teams: unknown[]; suggested: unknown[] }> = {},
) => ({
  items: [],
  teams: [],
  suggested: [],
  ...over,
});

async function showAccess(
  page: { visibility?: "organization" | "private"; grants?: ReturnType<typeof grants> },
  what: "project" | "team" = "project",
) {
  const posted: { path: string; body: unknown }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: Request) => {
      const { pathname } = new URL(input.url);
      const body = input.method === "POST" ? JSON.parse(await input.text()) : null;
      if (input.method === "POST") posted.push({ path: pathname, body });
      switch (pathname) {
        case "/v1/access-grants":
          return input.method === "POST"
            ? Response.json(page.grants ?? grants())
            : Response.json(page.grants ?? grants());
        case "/v1/access-grants/remove":
          return Response.json(grants());
        case "/v1/members":
          return Response.json({
            items: [
              { id: "mem_owner", name: "Wen Liu", role: "owner" },
              { id: "mem_ilse", name: "Ilse Brandt", role: "member" },
              { id: "mem_kofi", name: "Kofi Mensah", role: "member" },
            ],
          });
        case "/v1/teams":
          return Response.json({
            items: [
              { id: "tem_editors", name: "Editors" },
              { id: "tem_cartographers", name: "Cartographers" },
            ],
          });
        default:
          return new Response(null, { status: 404 });
      }
    }),
  );
  const root = createRootRoute();
  const page_ = createRoute({
    getParentRoute: () => root,
    path: "/settings",
    component: () => (
      <AccessBlock target={project} visibility={page.visibility ?? "private"} what={what} />
    ),
  });
  const router = createRouter({
    routeTree: root.addChildren([page_]),
    history: createMemoryHistory({ initialEntries: ["/settings"] }),
  });
  await router.load();
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider
          value={{
            origin: window.location.origin,
            organizationId: "org_test",
            memberId: "mem_owner",
            role: "owner",
            credential: { kind: "cookie" },
          }}
        >
          <RouterProvider router={router} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return posted;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("a project everyone sees says so instead of listing anybody", async () => {
  await showAccess({ visibility: "organization" });
  expect(await screen.findByText("Everyone in the organization sees this project.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Give access" })).toBeNull();
});

test("a private project with no grants says nobody else has access", async () => {
  await showAccess({});
  expect(await screen.findByText("Nobody else has access.")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Give access" })).toBeTruthy();
});

test("US-03.3 lists the members and the teams given a private project, and takes access away", async () => {
  const posted = await showAccess({
    grants: grants({
      items: [
        {
          member_id: "mem_ilse",
          name: "Ilse Brandt",
          role: "member",
          created_at: given,
          granted_by_member_id: "mem_owner",
        },
      ],
      teams: [
        {
          team_id: "tem_editors",
          name: "Editors",
          created_at: given,
          granted_by_member_id: "mem_owner",
        },
      ],
    }),
  });
  expect(await screen.findByText("Ilse Brandt")).toBeTruthy();
  expect(screen.getByText(/Given by Wen Liu on/)).toBeTruthy();
  expect(screen.getByText("Editors")).toBeTruthy();
  const remove = screen.getAllByRole("button", { name: "Remove access" });
  expect(remove).toHaveLength(2);
  const teamRow = remove.at(-1);
  fireEvent.click(teamRow as HTMLElement);
  await waitFor(() => expect(posted.length).toBe(1));
  expect(posted[0]).toEqual({
    path: "/v1/access-grants/remove",
    body: { project_id: "prj_field", member_id: null, subject_team_id: "tem_editors" },
  });
});

test("US-03.3 gives a private project to a team through the dialog", async () => {
  const posted = await showAccess({
    grants: grants({
      items: [
        {
          member_id: "mem_ilse",
          name: "Ilse Brandt",
          role: "member",
          created_at: given,
          granted_by_member_id: "mem_owner",
        },
      ],
    }),
  });
  fireEvent.click(await screen.findByRole("button", { name: "Give access" }));
  const dialog = await screen.findByRole("dialog");
  expect(dialog.textContent).toContain("Editors");
  expect(dialog.textContent).toContain("Kofi Mensah");
  expect(dialog.textContent).not.toContain("Ilse Brandt");
  fireEvent.click(screen.getByLabelText("Editors"));
  const submit = screen.getAllByRole("button", { name: "Give access" }).at(-1);
  fireEvent.click(submit as HTMLElement);
  await waitFor(() => expect(posted.length).toBe(1));
  expect(posted[0]).toEqual({
    path: "/v1/access-grants",
    body: { project_id: "prj_field", member_id: null, subject_team_id: "tem_editors" },
  });
});
