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
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../../api-session";
import type { Team } from "../queries";
import { TeamSettingsForm } from "./team-settings";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_dana",
  credential: { kind: "cookie" },
  role: "owner",
};

const worker = (id: string, name: string, hostname: string, extra = {}) => ({
  id,
  name,
  hostname,
  pool: null,
  revoked_at: null,
  ...extra,
});

const workers = [
  worker("wkr_studio", "Studio", "studio.local", { pool: "macs" }),
  worker("wkr_build", "build-01", "build-01", { pool: "linux" }),
  worker("wkr_old", "Old laptop", "old.local", {
    pool: "retired",
    revoked_at: "2026-11-01T00:00:00Z",
  }),
];

const members = [
  { id: "mem_dana", name: "Dana", role: "owner" },
  { id: "mem_mira", name: "Mira Kovač", role: "member" },
];

async function show(extra: Partial<Team> = {}) {
  const writes: { path: string; body: unknown }[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const { pathname } = new URL(input.url);
    if (input.method !== "GET") {
      writes.push({ path: pathname, body: await input.json() });
      return Response.json({ ...team, ...extra });
    }
    if (pathname === "/v1/workers") return Response.json({ items: workers, next_cursor: null });
    if (pathname === "/v1/members") return Response.json({ items: members });
    return Response.json({ items: [], next_cursor: null });
  });
  const team = {
    id: "tem_core",
    name: "Core team",
    purpose: "Builds the product",
    project_id: "prj_atlas",
    harness: "claude_code",
    harness_version_pin: null,
    disciplines: [],
    instructions: "",
    repo_access: "read",
    target_worker_id: null,
    target_pool: null,
    responsible_member_id: "mem_dana",
    visibility: "project",
    settings: {},
    grants: [],
    ...extra,
  } as unknown as Team;
  const router = createRouter({
    routeTree: createRootRoute({ component: () => <TeamSettingsForm team={team} /> }),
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
  return writes;
}

const texts = (label: string) =>
  Array.from((screen.getByLabelText(label) as HTMLSelectElement).options).map(
    (option) => option.text,
  );

test("a stored scope is shown as limiting nothing and one action saves the grant without it", async () => {
  const writes = await show({
    grants: [
      { capability: "repository", scope: "work" },
      { capability: "staffing", scope: "" },
    ],
  });
  await waitFor(() => expect(screen.getByText(/saved with a scope/)).toBeTruthy());
  expect(screen.getByText("repository — work")).toBeTruthy();
  expect(screen.queryByText("staffing —")).toBeNull();
  expect((screen.getByLabelText("Capability grants") as HTMLTextAreaElement).value).toBe(
    "repository\nstaffing",
  );
  fireEvent.click(screen.getByRole("button", { name: "Save them without their scopes" }));
  await waitFor(() => expect(writes).toHaveLength(1));
  expect(writes[0]?.body).toEqual({
    grants: [
      { capability: "repository", scope: "" },
      { capability: "staffing", scope: "" },
    ],
  });
});

test("a scope typed into the grants is refused with the reason", async () => {
  const writes = await show();
  fireEvent.change(screen.getByLabelText("Capability grants"), {
    target: { value: "repository:work" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Save settings" }));
  await waitFor(() =>
    expect(screen.getByText(/limited by its capability group alone/)).toBeTruthy(),
  );
  expect(writes).toHaveLength(0);
});

test("a team runs on a worker picked by name, with its host when that differs, and never a revoked one", async () => {
  await show({ target_worker_id: "wkr_build" });
  await waitFor(() =>
    expect(texts("Worker")).toEqual(["Choose a worker", "Studio (studio.local)", "build-01"]),
  );
  expect((screen.getByLabelText("Worker") as HTMLSelectElement).value).toBe("wkr_build");
});

test("a team runs in a pool picked from the pools its workers are in", async () => {
  await show({ target_pool: "macs" });
  await waitFor(() => expect(texts("Worker pool")).toEqual(["Choose a pool", "linux", "macs"]));
  expect((screen.getByLabelText("Worker pool") as HTMLSelectElement).value).toBe("macs");
});

test("the responsible member is picked by name, and the hint says whose credentials and budget a run uses", async () => {
  const writes = await show();
  await waitFor(() => expect(texts("Responsible member")).toEqual(["Dana", "Mira Kovač"]));
  expect(document.getElementById("team-responsible-hint")?.textContent).toBe(
    "Runs use their worker’s credentials. This member’s budget and permissions apply to the team’s runs unless an issue has another responsible member, and they answer the team’s asks and approvals by default.",
  );
  fireEvent.change(screen.getByLabelText("Responsible member"), { target: { value: "mem_mira" } });
  fireEvent.click(screen.getByRole("button", { name: "Save settings" }));
  await waitFor(() => expect(writes).toHaveLength(1));
  expect(writes[0]?.body).toEqual({ responsible_member_id: "mem_mira" });
});

test("a responsible member who has left stays chosen, named as a former member", async () => {
  await show({ responsible_member_id: "mem_gone" });
  await waitFor(() =>
    expect(texts("Responsible member")).toEqual(["A former member", "Dana", "Mira Kovač"]),
  );
});
