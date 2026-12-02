// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import type { Project, Team } from "../company/queries";
import type { IssueFilters } from "../use-issue-list";
import { IssueListFilters } from "./list-filters";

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

function wrap(children: ReactNode, role: ApiSession["role"] = "owner") {
  return (
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={{ ...session, role }}>
          {children}
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>
  );
}

const members = [
  { id: "mem_me", name: "Dana" },
  { id: "mem_mira", name: "Mira Kovač" },
];
const projects = [
  { id: "prj_atlas", name: "Atlas" },
  { id: "prj_editorial", name: "Editorial" },
] as Project[];
const teams = [
  { id: "tea_core", name: "Core team", project_id: "prj_atlas" },
  { id: "tea_desk", name: "Desk", project_id: "prj_editorial" },
] as Team[];

function show(filters: IssueFilters = {}) {
  vi.stubGlobal("fetch", async (input: Request) => {
    const { pathname } = new URL(input.url);
    if (pathname === "/v1/members") return Response.json({ items: members });
    if (pathname === "/v1/labels") return Response.json({ items: ["bug", "docs"] });
    return Response.json({ items: [] });
  });
  const onChange = vi.fn<(filters: IssueFilters) => void>();
  const view = render(
    wrap(
      <IssueListFilters
        filters={filters}
        onChange={onChange}
        projects={projects}
        teams={teams}
        memberId="mem_me"
        issues={[{ key: "OPS-7", title: "Launch the site" }]}
      />,
    ),
  );
  return { onChange, view };
}

function openAdvanced(container: HTMLElement) {
  const details = container.querySelector("details") as HTMLDetailsElement;
  details.open = true;
  fireEvent(details, new Event("toggle"));
}

test("the projects are chips, and choosing one filters by it", () => {
  const { onChange } = show();
  const group = screen.getByRole("radiogroup", { name: "Project" });
  expect(Array.from(group.querySelectorAll("label")).map((chip) => chip.textContent)).toEqual([
    "All projects",
    "Atlas",
    "Editorial",
  ]);
  expect((screen.getByRole("radio", { name: "All projects" }) as HTMLInputElement).checked).toBe(
    true,
  );
  expect(screen.queryByRole("radiogroup", { name: "Team" })).toBeNull();
  fireEvent.click(screen.getByRole("radio", { name: "Atlas" }));
  expect(onChange).toHaveBeenCalledWith({ project_id: "prj_atlas", assignee_team_id: undefined });
});

test("a chosen project shows only its own teams as chips", () => {
  const { onChange } = show({ project_id: "prj_atlas" });
  expect((screen.getByRole("radio", { name: "Atlas" }) as HTMLInputElement).checked).toBe(true);
  const group = screen.getByRole("radiogroup", { name: "Team" });
  expect(Array.from(group.querySelectorAll("label")).map((chip) => chip.textContent)).toEqual([
    "All teams",
    "Core team",
  ]);
  fireEvent.click(screen.getByRole("radio", { name: "Core team" }));
  expect(onChange).toHaveBeenCalledWith({ project_id: "prj_atlas", assignee_team_id: "tea_core" });
});

test("members, labels and parent issues are picked by name, and the filter keeps their ids", async () => {
  const { onChange, view } = show();
  openAdvanced(view.container);
  const options = (name: string) =>
    Array.from((screen.getByLabelText(name) as HTMLSelectElement).options).map(
      (option) => option.text,
    );
  await waitFor(() =>
    expect(options("Assigned member")).toEqual(["Any member", "Current member (me)", "Mira Kovač"]),
  );
  await waitFor(() => expect(options("Label")).toEqual(["Any label", "bug", "docs"]));
  const parent = screen.getByLabelText("Parent issue") as HTMLInputElement;
  const suggestion = view.container.querySelector(
    `datalist#${CSS.escape(parent.getAttribute("list") ?? "")} option`,
  ) as HTMLOptionElement;
  expect([suggestion.value, suggestion.textContent]).toEqual(["OPS-7", "Launch the site"]);
  fireEvent.change(screen.getByLabelText("Assigned member"), { target: { value: "mem_mira" } });
  fireEvent.change(screen.getByLabelText("Responsible member"), { target: { value: "me" } });
  fireEvent.change(screen.getByLabelText("Label"), { target: { value: "docs" } });
  fireEvent.change(parent, { target: { value: "OPS-7" } });
  fireEvent.click(screen.getByRole("button", { name: "Apply filters" }));
  expect(onChange).toHaveBeenLastCalledWith(
    expect.objectContaining({
      assignee_member_id: "mem_mira",
      responsible_member_id: "mem_me",
      label: "docs",
      parent_issue: "OPS-7",
    }),
  );
});

test("a filter on someone who left the organization stays, named as a former member", async () => {
  const { view } = show({ assignee_member_id: "mem_gone" });
  openAdvanced(view.container);
  const assigned = () => screen.getByLabelText("Assigned member") as HTMLSelectElement;
  await waitFor(() => expect(assigned().options).toHaveLength(4));
  expect(assigned().selectedOptions[0]?.text).toBe("A former member");
});
