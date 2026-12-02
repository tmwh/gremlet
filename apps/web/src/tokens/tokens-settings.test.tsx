// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { messages } from "../locales/en/messages.po";
import { TokensSettings } from "./tokens-settings";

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

const day = 86_400_000;
const token = (over: Record<string, unknown>) => ({
  id: "tok_1",
  name: "build server",
  last4: "k3Qd",
  audiences: ["api"],
  scopes: ["read"],
  member_id: "mem_test",
  created_at: new Date(Date.now() - 5 * day).toISOString(),
  expires_at: new Date(Date.now() + 12 * day).toISOString(),
  last_used_at: null,
  revoked_at: null,
  ...over,
});

const scopes = {
  items: [
    { name: "read", description: "Every read.", allowed_by_role: true, elevated: false },
    { name: "teams.manage", description: "Manage teams.", allowed_by_role: false, elevated: true },
    {
      name: "workers",
      description: "Change where teams run.",
      allowed_by_role: true,
      elevated: true,
    },
  ],
};

function mount(fetcher: (request: Request) => Promise<Response>) {
  vi.stubGlobal("fetch", vi.fn(fetcher));
  const i18n = setupI18n({ locale: "en", messages: { en: messages } });
  i18n.activate("en");
  render(
    <I18nProvider i18n={i18n}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <TokensSettings />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
}

test("an expired and a revoked token are dimmed and have no Revoke; an active one has it", async () => {
  mount(async (request) =>
    new URL(request.url).pathname.endsWith("/oauth-authorizations")
      ? Response.json({ items: [] })
      : Response.json({
          items: [
            token({ id: "tok_a", name: "active one" }),
            token({
              id: "tok_b",
              name: "old one",
              expires_at: new Date(Date.now() - day).toISOString(),
            }),
            token({ id: "tok_c", name: "gone one", revoked_at: new Date().toISOString() }),
          ],
        }),
  );
  await screen.findByText("active one");
  expect(screen.getByRole("button", { name: "Revoke active one" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Revoke old one" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Revoke gone one" })).toBeNull();
  const states = [...document.querySelectorAll("[data-token]")].map((row) =>
    row.getAttribute("data-token-state"),
  );
  expect(states).toEqual(["active", "expired", "revoked"]);
});

test("a scope the role lacks is greyed and cannot be ticked, and the list comes from the platform", async () => {
  mount(async (request) =>
    new URL(request.url).pathname.endsWith("/scopes")
      ? Response.json(scopes)
      : Response.json({ items: [] }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "New token" }));
  const dialog = await screen.findByRole("dialog");
  const read = await within(dialog).findByRole<HTMLInputElement>("checkbox", { name: /read/ });
  const teams = within(dialog).getByRole<HTMLInputElement>("checkbox", { name: /teams\.manage/ });
  expect(read.checked).toBe(false);
  expect(read.disabled).toBe(false);
  expect(teams.disabled).toBe(true);
  expect(within(dialog).getByText(/Your role does not allow this\./)).toBeTruthy();
});

test("a token is created from what was chosen, shown once, and forgotten when done", async () => {
  const secret = "gat_synthetic_value_0123456789";
  const posts: unknown[] = [];
  mount(async (request) => {
    const path = new URL(request.url).pathname;
    if (request.method === "POST") {
      posts.push(await request.json());
      return Response.json(
        { token: secret, api_token: token({ name: "ci", id: "tok_new" }) },
        { status: 201 },
      );
    }
    return path.endsWith("/scopes") ? Response.json(scopes) : Response.json({ items: [] });
  });
  fireEvent.click(await screen.findByRole("button", { name: "New token" }));
  const dialog = await screen.findByRole("dialog");
  await within(dialog).findByRole("checkbox", { name: /read/ });

  fireEvent.click(within(dialog).getByRole("button", { name: "Create token" }));
  expect(await within(dialog).findByText("Give it a name.")).toBeTruthy();
  fireEvent.change(within(dialog).getByLabelText("Name"), { target: { value: "ci" } });
  fireEvent.click(within(dialog).getByRole("button", { name: "Create token" }));
  expect(await within(dialog).findByText("Choose where it is used.")).toBeTruthy();
  fireEvent.click(
    within(dialog).getByRole("checkbox", { name: /CLI, REST and the change stream/ }),
  );
  fireEvent.click(within(dialog).getByRole("button", { name: "Create token" }));
  expect(await within(dialog).findByText("Tick at least one thing it may do.")).toBeTruthy();
  expect(posts).toEqual([]);
  fireEvent.click(within(dialog).getByRole("checkbox", { name: /read/ }));
  fireEvent.click(within(dialog).getByRole("button", { name: "Create token" }));

  const shown = await screen.findByDisplayValue(secret);
  expect((shown as HTMLInputElement).readOnly).toBe(true);
  expect(posts).toEqual([
    { name: "ci", audiences: ["api"], scopes: ["read"], expires_in_days: 30 },
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Done" }));
  await waitFor(() => expect(screen.queryByDisplayValue(secret)).toBeNull());
  expect(document.body.textContent).not.toContain(secret);
});

test("a token caller's refusal is worded, not echoed", async () => {
  mount(async (request) => {
    if (request.method === "POST")
      return Response.json(
        { code: "session_required", detail: "internal text", status: 403, title: "x", type: "x" },
        { status: 403 },
      );
    return new URL(request.url).pathname.endsWith("/scopes")
      ? Response.json(scopes)
      : Response.json({ items: [] });
  });
  fireEvent.click(await screen.findByRole("button", { name: "New token" }));
  const dialog = await screen.findByRole("dialog");
  await within(dialog).findByRole("checkbox", { name: /read/ });
  fireEvent.change(within(dialog).getByLabelText("Name"), { target: { value: "ci" } });
  fireEvent.click(within(dialog).getByRole("checkbox", { name: /MCP clients/ }));
  fireEvent.click(within(dialog).getByRole("checkbox", { name: /read/ }));
  fireEvent.click(within(dialog).getByRole("button", { name: "Create token" }));
  expect((await within(dialog).findByRole("alert")).textContent).toContain(
    "A token cannot make tokens",
  );
});

test("an elevated scope carries a warning, is never ticked beforehand, and is named before the value is shown", async () => {
  const posts: unknown[] = [];
  mount(async (request) => {
    const path = new URL(request.url).pathname;
    if (request.method === "POST") {
      posts.push(await request.json());
      return Response.json(
        { token: "gat_synthetic", api_token: token({ name: "ci", id: "tok_new" }) },
        { status: 201 },
      );
    }
    return path.endsWith("/scopes") ? Response.json(scopes) : Response.json({ items: [] });
  });
  fireEvent.click(await screen.findByRole("button", { name: "New token" }));
  const dialog = await screen.findByRole("dialog");
  const workers = await within(dialog).findByRole<HTMLInputElement>("checkbox", {
    name: /workers/,
  });
  expect(workers.checked).toBe(false);
  expect(dialog.querySelectorAll("[data-elevated]")).toHaveLength(2);
  expect(
    dialog.querySelector("[data-scope=read]")?.closest("label")?.querySelector("[data-elevated]"),
  ).toBeNull();

  fireEvent.change(within(dialog).getByLabelText("Name"), { target: { value: "ci" } });
  fireEvent.click(within(dialog).getByRole("checkbox", { name: /MCP clients/ }));
  fireEvent.click(within(dialog).getByRole("checkbox", { name: /read/ }));
  fireEvent.click(workers);
  fireEvent.click(within(dialog).getByRole("button", { name: "Create token" }));

  const confirm = await screen.findByRole("dialog");
  expect(confirm.textContent).toContain("workers");
  expect(confirm.textContent).not.toContain("read,");
  expect(posts).toEqual([]);
  expect(screen.queryByDisplayValue("gat_synthetic")).toBeNull();
  fireEvent.click(within(confirm).getByRole("button", { name: "Make the token" }));
  await screen.findByDisplayValue("gat_synthetic");
  expect(posts).toHaveLength(1);
});
