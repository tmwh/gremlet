// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { messages } from "../locales/en/messages.po";
import { MemberSettings } from "./member-settings";

vi.mock("../web-auth", () => ({
  useWebAuth: () => ({
    state: {
      kind: "signed-in",
      info: { organizations: [{ id: "org_test", name: "Gremlet HQ", role: "owner" }] },
    },
  }),
}));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const people = [
  {
    id: "mem_owner",
    name: "Tomás Herrera",
    role: "owner",
    email: "tomas@example.test",
    deactivated_at: null,
  },
  {
    id: "mem_aide",
    name: "Ilse Brandt",
    role: "admin",
    email: "ilse@example.test",
    deactivated_at: null,
  },
  {
    id: "mem_gone",
    name: "Noor Haddad",
    role: "member",
    email: "noor@example.test",
    deactivated_at: "2026-11-28T10:00:00Z",
  },
];

function json(body: unknown) {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { "content-type": "application/json" },
  });
}

function mount(session: Partial<ApiSession>) {
  const stubbed = vi.fn(async (input: RequestInfo | URL) => {
    const url = new URL(
      input instanceof Request ? input.url : String(input),
      window.location.origin,
    );
    if (url.pathname === "/v1/members") {
      const all = url.searchParams.get("include_deactivated") === "true";
      return json({ items: all ? people : people.filter((one) => !one.deactivated_at) });
    }
    if (url.pathname === "/v1/teams") return json({ items: [] });
    if (url.pathname === "/v1/invitations") return json({ items: [] });
    if (url.pathname.endsWith("/responsibilities")) {
      return json({
        member_id: "mem_gone",
        teams: [{ id: "team_core", name: "Core team" }],
        reporting_teams: [],
        issues: [
          {
            id: "iss_1",
            number: 142,
            title: "Ship the change",
            responsible: true,
            assigned: false,
          },
        ],
        live_runs: 0,
        personal_workers: [],
        hiring_policies: [],
        approvals: [],
      });
    }
    return json({});
  });
  vi.stubGlobal("fetch", stubbed);
  const i18n = setupI18n({ locale: "en", messages: { en: messages } });
  const cache = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <I18nProvider i18n={i18n}>
      <ApiSessionContext.Provider
        value={{
          origin: window.location.origin,
          organizationId: "org_test",
          memberId: "mem_owner",
          role: "owner",
          credential: { kind: "cookie" },
          ...session,
        }}
      >
        <QueryClientProvider client={cache}>
          <MemberSettings />
        </QueryClientProvider>
      </ApiSessionContext.Provider>
    </I18nProvider>,
  );
}

test("an owner reads every email, acts on other people, and sees who is deactivated with what is left", async () => {
  mount({});
  const list = await screen.findByRole("list", { name: "People" });
  const own = await within(list).findByText("Tomás Herrera");
  const ownRow = own.closest("li") as HTMLElement;
  expect(within(ownRow).getByText("You")).toBeTruthy();
  expect(within(ownRow).queryByRole("button", { name: "Deactivate…" })).toBeNull();
  expect(within(ownRow).getByTitle("Nobody changes their own role")).toBeTruthy();
  expect(within(ownRow).getByText("tomas@example.test")).toBeTruthy();

  const aideRow = within(list).getByText("Ilse Brandt").closest("li") as HTMLElement;
  expect(within(aideRow).getByText("ilse@example.test")).toBeTruthy();
  expect(
    within(aideRow).getByRole("button", { name: "Revoke tokens and connected apps" }),
  ).toBeTruthy();
  expect(within(aideRow).getByRole("button", { name: "Make a reset-password link" })).toBeTruthy();
  expect(within(aideRow).getByRole("button", { name: "Deactivate…" })).toBeTruthy();

  const block = await screen.findByRole("region", { name: "Deactivated" });
  expect(within(block).getByText("Noor Haddad")).toBeTruthy();
  expect(within(block).getByText(/deactivated Nov 28/)).toBeTruthy();
  expect(await within(block).findByRole("button", { name: "Left to hand over: 2" })).toBeTruthy();
  expect(within(block).getByRole("button", { name: "Reactivate" })).toBeTruthy();
});

test("an admin reads an owner's role as text, without the buttons on that row", async () => {
  mount({ memberId: "mem_aide", role: "admin" });
  const list = await screen.findByRole("list", { name: "People" });
  const ownerRow = (await within(list).findByText("Tomás Herrera")).closest("li") as HTMLElement;
  expect(within(ownerRow).getByTitle("Only an owner changes an owner's role")).toBeTruthy();
  expect(within(ownerRow).queryByRole("button", { name: "Deactivate…" })).toBeNull();
  expect(within(ownerRow).queryByRole("button", { name: "Make a reset-password link" })).toBeNull();
});
