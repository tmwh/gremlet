// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../../api-session";
import { guardDefaults } from "./guards-api";
import { RunGuardsSettings } from "./run-guards";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_test",
  credential: { kind: "cookie" },
  role: "owner",
};

function show(guards = guardDefaults, teams: unknown[] = [], role: ApiSession["role"] = "owner") {
  const writes: { path: string; body: unknown }[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const path = new URL(input.url).pathname;
    if (input.method === "GET")
      return Response.json(path === "/v1/teams" ? { items: teams } : { guards });
    writes.push({ path, body: await input.json() });
    return Response.json({ id: "x" });
  });
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={{ ...session, role }}>
          <RunGuardsSettings />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return writes;
}

const team = (id: string, name: string, settings: unknown = {}) => ({
  id,
  name,
  settings,
  archived_at: null,
  dismissed_at: null,
});

test("saves an organization value, and sends null for one set back to its default", async () => {
  const writes = show({ ...guardDefaults, issue_runs_per_hour: 20 });
  const form = await screen.findByRole("form", { name: "Organization run guards" });
  const field = (key: string) => form.querySelector(`[data-guard=${key}]`) as HTMLInputElement;
  expect(field("issue_runs_per_hour").value).toBe("20");
  fireEvent.change(field("attempt_limit"), { target: { value: "3" } });
  fireEvent.change(field("issue_runs_per_hour"), { target: { value: "12" } });
  fireEvent.click(within(form).getByRole("button", { name: "Save" }));
  await waitFor(() => expect(writes).toHaveLength(1));
  expect(writes[0]).toEqual({
    path: "/v1/organization/settings",
    body: {
      guards: {
        issue_runs_per_hour: null,
        team_runs_per_hour: null,
        no_progress_runs: null,
        retry_initial_seconds: null,
        retry_max_seconds: null,
        attempt_limit: 3,
      },
    },
  });
  await screen.findByText("Saved. It applies from the next run.");
});

test("refuses a value out of range in a sentence and sends nothing", async () => {
  const writes = show();
  const form = await screen.findByRole("form", { name: "Organization run guards" });
  fireEvent.change(form.querySelector("[data-guard=attempt_limit]") as HTMLInputElement, {
    target: { value: "101" },
  });
  fireEvent.click(within(form).getByRole("button", { name: "Save" }));
  expect(within(form).getByRole("alert").textContent).toBe(
    "Attempts before the run ends as failed: enter a whole number from 1 to 100, or leave it empty.",
  );
  expect(writes).toEqual([]);
});

test("lists the teams that have values of their own, and says when one changes nothing", async () => {
  show(guardDefaults, [
    team("tem_1", "Core team", { guards: { issue_runs_per_hour: 6, attempt_limit: 9 }, keep: 1 }),
    team("tem_2", "Docs team"),
  ]);
  const row = await screen.findByText("Core team");
  const item = row.closest("[data-guard-team]") as HTMLElement;
  expect(item.querySelector("[data-guard-chip=issue_runs_per_hour]")?.textContent).toBe(
    "Runs one issue may start in an hour: 6",
  );
  expect(item.querySelector("[data-guard-chip=attempt_limit]")?.textContent).toContain(
    "changes nothing: the organization's is 5",
  );
  expect(screen.queryByText("Docs team", { selector: "span" })).toBeNull();
});

test("saves a team's narrower values and keeps the rest of its settings", async () => {
  const writes = show(guardDefaults, [
    team("tem_1", "Core team", { guards: { issue_runs_per_hour: 6 }, keep: 1 }),
  ]);
  fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
  const form = screen.getByRole("form", { name: "Narrower values for Core team" });
  fireEvent.change(form.querySelector("[data-guard=issue_runs_per_hour]") as HTMLInputElement, {
    target: { value: "" },
  });
  fireEvent.change(form.querySelector("[data-guard=no_progress_runs]") as HTMLInputElement, {
    target: { value: "3" },
  });
  fireEvent.click(within(form).getByRole("button", { name: "Save" }));
  await waitFor(() => expect(writes).toHaveLength(1));
  expect(writes[0]).toEqual({
    path: "/v1/teams/tem_1/update",
    body: { settings: { keep: 1, guards: { no_progress_runs: 3 } } },
  });
});

test("gives a team without values a form from the list", async () => {
  show(guardDefaults, [team("tem_2", "Docs team")]);
  expect(await screen.findByText("No team has values of its own.")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Give a team values of its own"), {
    target: { value: "tem_2" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Set values" }));
  expect(screen.getByRole("form", { name: "Narrower values for Docs team" })).toBeTruthy();
});

test("a member who is not an owner or admin reads the guards and cannot change them", async () => {
  show(
    guardDefaults,
    [
      team("tem_1", "Core team", { guards: { issue_runs_per_hour: 6 } }),
      team("tem_2", "Docs team"),
    ],
    "member",
  );
  const form = await screen.findByRole("form", { name: "Organization run guards" });
  expect(screen.getByText("Only owners and admins can change the run guards.")).toBeTruthy();
  expect((form.querySelector("[data-guard=attempt_limit]") as HTMLInputElement).readOnly).toBe(
    true,
  );
  expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Edit" })).toBeNull();
  expect(screen.queryByLabelText("Give a team values of its own")).toBeNull();
  expect(document.querySelector("[data-guard-chip=issue_runs_per_hour]")).toBeTruthy();
});

test("an admin gets the controls", async () => {
  show(guardDefaults, [], "admin");
  await screen.findByRole("form", { name: "Organization run guards" });
  expect(screen.getByRole("button", { name: "Save" })).toBeTruthy();
  expect(document.querySelector("[data-read-only]")).toBeNull();
});
