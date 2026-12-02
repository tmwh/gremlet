// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { messages } from "../locales/en/messages.po";
import { SignIns } from "./sign-ins";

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

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_test",
  credential: { kind: "cookie" },
  role: "member",
};

const signIn = (over: Record<string, unknown>) => ({
  id: "oau_1",
  audiences: ["mcp"],
  client: { id: "c", name: "Quill", kind: "metadata_document", host: "quill.example.com" },
  expires_at: new Date(Date.now() + 80 * 86_400_000).toISOString(),
  last_used_at: null,
  scopes: ["read", "issues"],
  signed_in_at: new Date(Date.now() - 86_400_000).toISOString(),
  ...over,
});

const problem = (status: number) =>
  new Response(JSON.stringify({ code: "x", status, title: "x", type: "about:blank" }), {
    status,
    headers: { "content-type": "application/problem+json" },
  });

function mount(fetcher: (request: Request) => Promise<Response>) {
  vi.stubGlobal("fetch", vi.fn(fetcher));
  const i18n = setupI18n({ locale: "en", messages: { en: messages } });
  i18n.activate("en");
  render(
    <I18nProvider i18n={i18n}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <SignIns />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
}

test("each sign-in shows its quoted name with its host, and a self-registered app is not verified", async () => {
  mount(async () =>
    Response.json({
      items: [
        signIn({}),
        signIn({
          id: "oau_2",
          client: {
            id: "d",
            name: "Gremlet Desktop",
            kind: "registered",
            host: "evil.example.net",
          },
        }),
        signIn({
          id: "oau_3",
          client: { id: "gremlet-cli", name: "Gremlet CLI", kind: "builtin", host: null },
        }),
      ],
    }),
  );
  await screen.findByText(/“Quill”/);
  const rows = [...document.querySelectorAll("[data-sign-in]")];
  expect(rows[0]?.textContent).toContain("quill.example.com");
  expect(rows[0]?.querySelector("[data-not-verified]")).toBeNull();
  expect(rows[1]?.textContent).toContain("evil.example.net");
  expect(rows[1]?.querySelector("[data-not-verified]")).toBeTruthy();
  expect(rows[2]?.textContent).toContain("part of Gremlet");
  expect(rows[2]?.textContent?.startsWith("“")).toBe(false);
  expect(rows[0]?.textContent?.startsWith("“Quill”")).toBe(true);
  expect(rows[0]?.querySelector("[data-audiences]")?.textContent).toContain("MCP clients");
  expect(rows[0]?.textContent).toMatch(/Signed in .*\d{1,2}:\d{2}/);
  expect(screen.getByText(/What you allowed to act as you in Gremlet HQ/)).toBeTruthy();
});

test("an empty list says what appears here", async () => {
  mount(async () => Response.json({ items: [] }));
  expect(await screen.findByText(/Nothing is connected\./)).toBeTruthy();
});

test("a list that fails says so and tries again on request", async () => {
  let reads = 0;
  mount(async () => {
    reads += 1;
    return reads === 1 ? problem(500) : Response.json({ items: [signIn({})] });
  });
  expect(await screen.findByText("Could not load this list.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(await screen.findByText(/“Quill”/)).toBeTruthy();
});

test("revoking asks once, sends the sign-in's id, and says when it fails", async () => {
  let revokes = 0;
  const posted: unknown[] = [];
  mount(async (request) => {
    if (request.method === "POST") {
      posted.push(await request.json());
      revokes += 1;
      return revokes === 1 ? problem(500) : Response.json({ id: "oau_1", revoked: true });
    }
    return Response.json({ items: revokes > 1 ? [] : [signIn({})] });
  });
  fireEvent.click(await screen.findByRole("button", { name: "Revoke Quill" }));
  const dialog = await screen.findByRole("dialog");
  expect(within(dialog).getByText(/has to ask you again/)).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "Disconnect" }));
  expect(await within(dialog).findByText("Could not disconnect it. Try again.")).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "Disconnect" }));
  await waitFor(() => expect(screen.getByText(/Nothing is connected\./)).toBeTruthy());
  expect(posted).toEqual([{ id: "oau_1" }, { id: "oau_1" }]);
});
