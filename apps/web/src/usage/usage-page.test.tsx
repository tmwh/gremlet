// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { UsagePage } from "./usage-page";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const session = (role: ApiSession["role"]): ApiSession => ({
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_test",
  credential: { kind: "cookie" },
  role,
});

const sum = (key: string | null, extra = {}) => ({
  key,
  records: 3,
  input_tokens: 1_500_000,
  output_tokens: 500_000,
  cached_input_tokens: 0,
  duration_ms: 7_200_000,
  cost_reported: 1.5,
  cost_estimated: null,
  unpriced_records: 0,
  ...extra,
});

const budget = (extra = {}) => ({
  id: "bud_1",
  scope: "team",
  scope_id: "tem_core",
  metric: "run_seconds",
  period: "week",
  limit: 72_000,
  used: 72_000,
  held: true,
  thresholds: [50, 80, 100],
  carved: { count: 0, sum_of_limits: 0 },
  period_start: "2026-11-30T00:00:00Z",
  created_at: "2026-11-30T00:00:00Z",
  updated_at: "2026-11-30T00:00:00Z",
  ...extra,
});

function show(
  role: ApiSession["role"],
  data: { prices?: unknown[]; budgets?: unknown[]; usage?: Record<string, unknown[]> },
) {
  const writes: { path: string; body: unknown }[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const url = new URL(input.url);
    if (input.method === "POST") {
      writes.push({ path: url.pathname, body: await input.json() });
      return Response.json({});
    }
    if (url.pathname === "/v1/usage")
      return Response.json({
        group_by: url.searchParams.get("group_by"),
        items: data.usage?.[url.searchParams.get("group_by") ?? "organization"] ?? [],
      });
    if (url.pathname === "/v1/budgets") return Response.json({ items: data.budgets ?? [] });
    if (url.pathname === "/v1/model-prices") return Response.json({ items: data.prices ?? [] });
    if (url.pathname === "/v1/teams")
      return Response.json({ items: [{ id: "tem_core", name: "Core team", project_id: "prj_1" }] });
    if (url.pathname === "/v1/projects")
      return Response.json({ items: [{ id: "prj_1", name: "Shop", key: "SHOP" }] });
    return Response.json({ items: [] });
  });
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session(role)}>
          <UsagePage />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return writes;
}

test("shows the period's tiles and the usage by team, project and model", async () => {
  show("owner", {
    usage: {
      organization: [sum(null, { cost_estimated: 0.5, unpriced_records: 2 })],
      run: [sum("run_1"), sum("run_2")],
      team: [sum("tem_core", { cost_estimated: 0.5 })],
      project: [sum("prj_1")],
      model: [sum("gpt-x")],
    },
  });
  const tiles = await screen.findByText("Run time", { selector: "[data-tile] p" });
  expect(tiles).toBeTruthy();
  await waitFor(() =>
    expect(document.querySelector('[data-tile="Tokens"]')?.textContent).toContain("2.0M"),
  );
  expect(document.querySelector('[data-tile="Run time"]')?.textContent).toContain("2.0 h");
  expect(document.querySelector('[data-tile="Runs"]')?.textContent).toContain("2");
  expect(document.querySelector('[data-tile="Cost"]')?.textContent).toContain("$2.00");
  expect(document.querySelector('[data-tile="Cost"]')?.textContent).toContain("Estimate");
  expect(await screen.findByText(/2 usage reports have no price/)).toBeTruthy();
  const team = await waitFor(() => {
    const row = document.querySelector('[data-usage-by="team"] [data-usage-row="tem_core"]');
    if (!row) throw new Error("no row");
    return row;
  });
  expect(team.textContent).toContain("Core team");
  expect(
    document.querySelector('[data-usage-by="project"] [data-usage-row="prj_1"]')?.textContent,
  ).toContain("Shop");
  expect(document.querySelector('[data-usage-by="model"] [data-usage-row="gpt-x"]')).toBeTruthy();
  fireEvent.click(screen.getByRole("tab", { name: "This month" }));
  await waitFor(() =>
    expect(screen.getByRole("tab", { name: "This month" }).getAttribute("aria-selected")).toBe(
      "true",
    ),
  );
});

test("a held budget says it is paused and is raised with the same scope, measure and period", async () => {
  const writes = show("admin", { budgets: [budget()], prices: [] });
  const row = await waitFor(() => {
    const found = document.querySelector("[data-budget=bud_1]");
    if (!found) throw new Error("no budget");
    return found as HTMLElement;
  });
  expect(row.textContent).toContain("Core team");
  expect(row.textContent).toContain("Paused");
  expect(row.textContent).toContain("20 h of 20 h");
  fireEvent.click(within(row).getByRole("button", { name: "Raise" }));
  const send = within(row).getByRole("button", { name: "Raise and resume" });
  expect((send as HTMLButtonElement).disabled).toBe(true);
  fireEvent.change(within(row).getByLabelText(/New limit/), { target: { value: "25" } });
  fireEvent.click(within(row).getByRole("button", { name: "Raise to 25 h and resume" }));
  await waitFor(() =>
    expect(writes).toContainEqual({
      path: "/v1/budgets",
      body: {
        carve: false,
        metric: "run_seconds",
        period: "week",
        limit: 90_000,
        thresholds: [50, 80, 100],
        team_id: "tem_core",
      },
    }),
  );
});

test("a budget within its limit has nothing to raise, and a member cannot set or raise anything", async () => {
  show("member", { budgets: [budget({ held: false, used: 100 })] });
  await waitFor(() => expect(document.querySelector("[data-budget=bud_1]")).toBeTruthy());
  expect(document.querySelector("[data-budget-state=within]")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Raise" })).toBeNull();
  expect(document.querySelector("[data-new-budget]")).toBeNull();
  expect(document.querySelector("[data-new-price]")).toBeNull();
});

test("with no prices, it says money budgets work only after prices are set, and sets one", async () => {
  const writes = show("owner", { prices: [] });
  const empty = await screen.findByText(/Money budgets work only after prices are set/);
  expect(empty.textContent).toContain("no default prices ship");
  fireEvent.change(screen.getByLabelText("Measure"), { target: { value: "cost" } });
  expect(document.querySelector("[data-cost-needs-prices]")).toBeTruthy();
  const form = document.querySelector("[data-new-price]") as HTMLElement;
  fireEvent.change(within(form).getByLabelText("Provider"), { target: { value: "openai" } });
  fireEvent.change(within(form).getByLabelText("Model"), { target: { value: "gpt-x" } });
  fireEvent.change(within(form).getByLabelText(/^Input/), { target: { value: "2" } });
  fireEvent.change(within(form).getByLabelText(/^Output/), { target: { value: "8" } });
  fireEvent.click(within(form).getByRole("button", { name: "Set price" }));
  await waitFor(() =>
    expect(writes).toContainEqual({
      path: "/v1/model-prices",
      body: {
        provider: "openai",
        model: "gpt-x",
        input_per_mtok: 2,
        output_per_mtok: 8,
        cached_input_per_mtok: null,
      },
    }),
  );
});

test("a price table lists what is set", async () => {
  show("owner", {
    prices: [
      {
        id: "mpr_1",
        provider: "openai",
        model: "gpt-x",
        input_per_mtok: 2,
        output_per_mtok: 8,
        cached_input_per_mtok: 0.5,
        effective_from: "2026-12-01T00:00:00Z",
      },
    ],
  });
  const row = await waitFor(() => {
    const found = document.querySelector("[data-price=mpr_1]");
    if (!found) throw new Error("no price");
    return found;
  });
  expect(row.textContent).toContain("openai / gpt-x");
  expect(document.querySelector("[data-prices-empty]")).toBeNull();
});
