// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../../api-session";
import type { Team } from "../queries";
import { CompactionBlock } from "./compaction-block";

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

function show(settings: Record<string, unknown>, extra: Partial<Team> = {}, offers?: boolean) {
  const writes: { path: string; body: unknown }[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const url = new URL(input.url);
    if (url.pathname === "/v1/harnesses" && offers !== undefined)
      return Response.json({
        items: [{ harness: extra.harness ?? "codex", compaction_threshold: offers }],
      });
    writes.push({ path: url.pathname, body: await input.json() });
    return Response.json({ id: "tem_1" });
  });
  const team = { id: "tem_1", name: "Core team", settings, ...extra } as unknown as Team;
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <CompactionBlock team={team} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return writes;
}

test("says the harness's own threshold applies when nothing is set", () => {
  show({});
  expect(document.querySelector("[data-compaction-source=default]")?.textContent).toContain(
    "The harness’s own. Nothing is set for this team.",
  );
  expect(screen.queryByRole("button", { name: "Use the harness’s own" })).toBeNull();
});

test("refuses a value below the minimum in a sentence, and sends nothing", () => {
  const writes = show({});
  fireEvent.change(screen.getByLabelText("Tokens"), { target: { value: "29999" } });
  fireEvent.click(screen.getByRole("button", { name: "Set threshold" }));
  expect(screen.getByRole("alert").textContent).toBe(
    "The least it can be is 30,000 tokens: below that, a harness compacts before every request.",
  );
  expect(writes).toEqual([]);
  fireEvent.change(screen.getByLabelText("Tokens"), { target: { value: "20000000" } });
  fireEvent.click(screen.getByRole("button", { name: "Set threshold" }));
  expect(screen.getByRole("alert").textContent).toBe("The most it can be is 10,000,000 tokens.");
  fireEvent.change(screen.getByLabelText("Tokens"), { target: { value: "12.5" } });
  fireEvent.click(screen.getByRole("button", { name: "Set threshold" }));
  expect(screen.getByRole("alert").textContent).toBe("Enter a whole number of tokens.");
  expect(writes).toEqual([]);
});

test("sets the threshold and keeps the team's other settings", async () => {
  const writes = show({ review: { depth: 2 } });
  fireEvent.change(screen.getByLabelText("Tokens"), { target: { value: "30000" } });
  fireEvent.click(screen.getByRole("button", { name: "Set threshold" }));
  await waitFor(() =>
    expect(writes).toContainEqual({
      path: "/v1/teams/tem_1/update",
      body: { settings: { review: { depth: 2 }, compaction: { threshold_tokens: 30_000 } } },
    }),
  );
});

test("shows what is set and clears it back to the harness's own", async () => {
  const writes = show({ compaction: { threshold_tokens: 120_000 } });
  expect(document.querySelector("[data-compaction-source=set]")?.textContent).toContain(
    "Set for this team: 120,000 tokens.",
  );
  fireEvent.click(screen.getByRole("button", { name: "Use the harness’s own" }));
  await waitFor(() =>
    expect(writes).toContainEqual({
      path: "/v1/teams/tem_1/update",
      body: { settings: { compaction: { threshold_tokens: null } } },
    }),
  );
});

test("an archived team's threshold is shown but not edited", () => {
  show({ compaction: { threshold_tokens: 50_000 } }, { archived_at: "2026-12-01T00:00:00Z" });
  expect(screen.queryByLabelText("Tokens")).toBeNull();
  expect(document.querySelector("[data-compaction-source=set]")).toBeTruthy();
});

test("AGT-23 offers the control where the harness takes a threshold", async () => {
  show({}, { harness: "codex" } as Partial<Team>, true);
  await waitFor(() => expect(screen.getByLabelText("Tokens")).toBeTruthy());
  expect(document.querySelector("[data-compaction-offers=yes]")).toBeTruthy();
});

test("AGT-23 offers no control where the harness keeps its own compaction size", async () => {
  show({}, { harness: "codex" } as Partial<Team>, false);
  await waitFor(() => expect(document.querySelector("[data-compaction-offers=no]")).toBeTruthy());
  expect(screen.queryByLabelText("Tokens")).toBeNull();
  expect(screen.queryByRole("button", { name: "Set threshold" })).toBeNull();
  expect(screen.getByText(/keeps its own compaction size, so a team cannot set one/)).toBeTruthy();
});
