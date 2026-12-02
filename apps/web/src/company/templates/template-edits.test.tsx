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
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../../api-session";
import type { Team } from "../queries";
import { ChildEntries } from "./child-entries";
import { SaveTeamAsTemplate } from "./save-team";
import type { TemplateDetail } from "./template-api";

const node = { name: "Release", harness: "codex" as const, lead: { name: "Lead" } };
const crew: TemplateDetail = {
  slug: "release-crew",
  name: "Release crew",
  description: "",
  source: "authored",
  current_version: 2,
  versions: [],
  version: {
    version: 2,
    note: "",
    node,
    children: [
      {
        key: "docs",
        template: "docs-desk",
        version: 1,
        latest_version: 2,
        min_standing: 0,
        max_total: 2,
        project: "inherit",
      },
    ],
  },
};
const docs = { ...crew, slug: "docs-desk", name: "Docs desk", current_version: 2 };

function serve(posts: (path: string, body: unknown) => unknown) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) => {
      const path = new URL(request.url).pathname;
      if (path === "/v1/templates") return Response.json({ items: [crew, docs] });
      if (request.method === "POST") return Response.json(posts(path, await request.json()));
      throw new Error(`Unexpected request to ${path}`);
    }),
  );
}

function show(element: ReactNode) {
  const root = createRootRoute();
  const page = createRoute({ getParentRoute: () => root, path: "/", component: () => element });
  const templates = createRoute({ getParentRoute: () => root, path: "/settings/templates" });
  const router = createRouter({
    routeTree: root.addChildren([page, templates]),
    history: createMemoryHistory({ initialEntries: ["/"] }),
  });
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider
          value={{
            origin: window.location.origin,
            organizationId: "org_test",
            memberId: "mem_test",
            credential: { kind: "cookie" },
            role: "owner",
          }}
        >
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

test("saves a team as a new template, or as the next version of one the organization has", async () => {
  const saves = vi.fn();
  serve((path, body) => {
    saves(path, body);
    return { ...crew, slug: "core-team", name: "Core team", current_version: 1 };
  });
  show(<SaveTeamAsTemplate team={{ id: "team_core", name: "Core Team!" } as Team} />);
  expect(await screen.findByLabelText("Short name")).toHaveProperty("value", "core-team");
  fireEvent.click(screen.getByRole("button", { name: "Save the template" }));
  expect(await screen.findByText(/Saved as Core team, version 1\./)).toBeTruthy();
  expect(saves).toHaveBeenCalledWith("/v1/teams/team_core/save-as-template", {
    template: "core-team",
    name: "Core Team!",
  });
  cleanup();

  show(<SaveTeamAsTemplate team={{ id: "team_core", name: "Core" } as Team} />);
  await screen.findByRole("option", { name: "The next version of Release crew" });
  fireEvent.change(screen.getByLabelText("Save as"), { target: { value: "release-crew" } });
  expect(screen.queryByLabelText("Short name")).toBeNull();
  fireEvent.change(screen.getByLabelText("What changed"), { target: { value: "Two reviewers" } });
  fireEvent.click(screen.getByRole("button", { name: "Save version 3" }));
  await waitFor(() =>
    expect(saves).toHaveBeenLastCalledWith("/v1/teams/team_core/save-as-template", {
      template: "release-crew",
      note: "Two reviewers",
    }),
  );
});

test("publishes changed child entries as the template's next version", async () => {
  const publishes = vi.fn();
  serve((path, body) => {
    publishes(path, body);
    return { ...crew, current_version: 3 };
  });
  show(<ChildEntries template={crew} />);
  await screen.findByRole("option", { name: "Docs desk" });
  fireEvent.change(screen.getByLabelText("Up to"), { target: { value: "0" } });
  expect(screen.getByRole("alert").textContent).toContain("cannot start with more teams");
  fireEvent.change(screen.getByLabelText("Up to"), { target: { value: "3" } });
  fireEvent.change(screen.getByLabelText("Version"), { target: { value: "2" } });
  expect(screen.getByText("1 change not published")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Publish version 3" }));
  await waitFor(() => expect(publishes).toHaveBeenCalled());
  expect(publishes).toHaveBeenCalledWith("/v1/templates/release-crew/publish", {
    version: {
      node,
      children: [
        {
          key: "docs",
          template: "docs-desk",
          version: 2,
          min_standing: 0,
          max_total: 3,
          project: "inherit",
        },
      ],
    },
  });
});
