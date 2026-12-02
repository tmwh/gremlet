// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../../api-session";
import { HireDialog } from "../teams/hire-dialog";

const template = {
  slug: "development-codex",
  name: "Development (Codex)",
  description: "One development team on Codex CLI.",
  source: "builtin",
  current_version: 1,
  versions: [{ version: 1, note: "", team_ids: [] }],
};

const preview = (hash: string) => ({
  hash,
  template: "development-codex",
  version: 1,
  projects: [],
  defaults: [
    {
      path: "builders",
      field: "responsible_member_id",
      value: "mem_mira",
      reason:
        "the member who instantiates the template becomes every team's responsible member, whose budget the teams' runs count against",
    },
    { path: "builders", field: "target_pool", value: null, reason: "any worker" },
    {
      path: "builders",
      field: "lead.tools",
      value: null,
      reason: "the tools of the team's harness",
    },
  ],
  teams: [
    {
      path: "builders",
      template: "development-codex",
      version: 1,
      name: "Builders",
      slug: "builders",
      key: "BLD",
      project: { id: "prj_shop", key: "SHOP", name: "Shop", new: false },
      harness: "codex",
      repo_access: "write",
      responsible_member_id: "mem_mira",
      reports_to_member_id: "mem_mira",
      grants: [],
      agents: [{ kind: "lead", name: "Lead", model: "gpt-6-luna", effort: "low" }],
      rules: [],
      children: [{ key: "review", template: "review", version: 1, min_standing: 0, max_total: 2 }],
    },
  ],
});

function setup() {
  const previews = vi.fn();
  const hires = vi.fn();
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) => {
      const path = new URL(request.url).pathname;
      if (path === "/v1/projects") return Response.json({ items: [] });
      if (path === "/v1/workers" || path === "/v1/workers/logins")
        return Response.json({ items: [] });
      if (path === "/v1/teams") return Response.json({ items: [] });
      if (path === "/v1/budgets")
        return Response.json({
          items: [
            {
              id: "bud_shop",
              scope: "project",
              scope_id: "prj_shop",
              metric: "run_seconds",
              period: "week",
              limit: 144000,
              used: 0,
              held: false,
              thresholds: [50, 80],
            },
          ],
        });
      if (path === "/v1/members")
        return Response.json({ items: [{ id: "mem_mira", name: "Mira" }] });
      if (path === "/v1/templates") return Response.json({ items: [template] });
      if (path === "/v1/templates/development-codex") {
        return Response.json({
          ...template,
          version: {
            version: 1,
            note: "",
            node: { name: "Builders", harness: "codex", lead: { name: "Lead" } },
            children: [],
          },
        });
      }
      if (path === "/v1/templates/development-codex/instantiate-preview") {
        previews(await request.json());
        return Response.json(preview(`hash-${previews.mock.calls.length}`));
      }
      if (path === "/v1/templates/development-codex/instantiate") {
        const body = await request.json();
        hires(body);
        return body.preview_hash === "hash-1"
          ? Response.json(
              {
                title: "Conflict",
                status: 409,
                code: "preview_changed",
                detail: "the preview changed",
              },
              { status: 409 },
            )
          : Response.json({ teams: [{ id: "team_new", name: "Builders", agents: [] }] });
      }
      throw new Error(`Unexpected request to ${path}`);
    }),
  );
  const onCreated = vi.fn();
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
          <HireDialog projectId="prj_shop" onCreated={onCreated} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return { previews, hires, onCreated };
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("hires from a template against its preview, and previews again when something changed", async () => {
  const { previews, hires, onCreated } = setup();
  fireEvent.click(screen.getByRole("button", { name: "Hire a team" }));
  fireEvent.click(await screen.findByRole("radio", { name: /^Development \(Codex\)/ }));
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  fireEvent.click(screen.getByRole("button", { name: "Review" }));
  expect(await screen.findByText("Everything this creates")).toBeTruthy();
  expect(previews).toHaveBeenCalledWith({ project_id: "prj_shop" });
  expect(screen.getByText(/gpt-6-luna/)).toBeTruthy();
  const runs = document.querySelector('[data-preview-list="runs"]') as HTMLElement;
  await waitFor(() =>
    expect(runs.textContent).toContain(
      "Builders · runs on any worker, the project's default · reports to Mira · Mira pays for its runs",
    ),
  );
  const limits = document.querySelector('[data-preview-list="limits"]') as HTMLElement;
  expect(limits.textContent).toContain("review under Builders: 0 at the start, up to 2");
  await waitFor(() => expect(limits.textContent).toContain("Shop: 40 h of run time a week"));
  const defaults = document.querySelector("[data-preview-defaults]") as HTMLElement;
  expect(defaults.textContent).toContain("Defaults Gremlet applies");
  await waitFor(() => expect(defaults.textContent).toContain("Builders · Who pays: Mira"));
  expect(defaults.textContent).toContain("Builders · Where it runs: the project's default pool");
  expect(defaults.textContent).toContain("Builders · Tools of the lead: the harness's own");
  expect(defaults.textContent).toContain(
    "The member who instantiates the template becomes every team's responsible member, whose budget the teams' runs count against.",
  );
  expect(defaults.textContent).not.toContain("mem_mira");
  expect(defaults.textContent).not.toContain("responsible_member_id");

  fireEvent.click(screen.getByRole("button", { name: "Hire Builders" }));
  expect(await screen.findByText(/Something changed here since this preview/)).toBeTruthy();
  expect(hires).toHaveBeenLastCalledWith({ project_id: "prj_shop", preview_hash: "hash-1" });
  expect(onCreated).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "Preview again" }));
  await waitFor(() => expect(previews).toHaveBeenCalledTimes(2));
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "Hire Builders" })).toHaveProperty("disabled", false),
  );
  fireEvent.click(screen.getByRole("button", { name: "Hire Builders" }));
  await waitFor(() => expect(onCreated).toHaveBeenCalled());
  expect(hires).toHaveBeenLastCalledWith({ project_id: "prj_shop", preview_hash: "hash-2" });
});
