// @vitest-environment jsdom
import type { components } from "@gremlet/api-client";
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { AccountsSettings, WorkerAccounts } from "./worker-accounts";

vi.mock("./sign-in-terminal", () => ({
  SignInTerminal: () => <section aria-label="Sign-in terminal" />,
}));

type Schemas = components["schemas"];
const worker: Schemas["Worker"] = {
  id: "wkr_fixture",
  status: "online",
  availability: "accepting",
  hostname: "atlas",
  os: "linux",
  arch: "aarch64",
  created_at: "2026-12-01T00:00:00Z",
  key_fingerprint: "fixture",
  labels: {},
  workspace_modes: ["worktree"],
};

const risk: Schemas["Notice"] = {
  kind: "risk",
  confirmation: "anthropic",
  text: "Fixture notice: the provider may restrict the account.",
  version: 8,
};
const subscription: Schemas["Account"] = {
  id: "acct_fixture",
  member_id: "mem_fixture",
  harness: "oh_my_pi",
  provider: "anthropic",
  kind: "subscription",
  label: "My subscription",
  official_client: false,
  blocked: "needs_acknowledgement",
  notice: risk,
  presence: [],
  allow_as_fallback: false,
  limits: [],
  created_at: "2026-12-01T00:00:00Z",
};

function mount(child: ReactNode, role: ApiSession["role"] = "owner") {
  const cache = new QueryClient();
  const session: ApiSession = {
    origin: window.location.origin,
    organizationId: "org_fixture",
    memberId: "mem_fixture",
    credential: { kind: "cookie" },
    role,
  };
  const i18n = setupI18n({ locale: "en", messages: { en: {} } });
  render(
    <I18nProvider i18n={i18n}>
      <QueryClientProvider client={cache}>
        <ApiSessionContext.Provider value={session}>{child}</ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return cache;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("US-07.1–2 acknowledges the exact risk notice and only mounts the terminal on explicit sign-in", async () => {
  let account = subscription;
  const fetcher = vi.fn(async (request: Request) => {
    const path = new URL(request.url).pathname;
    if (path === "/v1/organization") return Response.json({ unofficial_client_logins: "allowed" });
    if (path === "/v1/accounts/acknowledge") {
      expect(await request.json()).toEqual({
        account_id: subscription.id,
        notice_version: risk.version,
        confirmation: "anthropic",
      });
      account = { ...account, acknowledged_version: risk.version, blocked: null };
      return Response.json(account);
    }
    return Response.json({ items: [account] });
  });
  vi.stubGlobal("fetch", fetcher);
  mount(<WorkerAccounts worker={worker} />);
  fireEvent.click(await screen.findByRole("button", { name: "Read provider notice" }));
  expect(screen.getByText(risk.text)).toBeDefined();
  expect(screen.queryByRole("button", { name: "Sign in" })).toBeNull();
  expect(screen.queryByRole("region", { name: "Sign-in terminal" })).toBeNull();
  const acknowledge = screen.getByRole<HTMLButtonElement>("button", { name: "Acknowledge notice" });
  const confirmation = screen.getByLabelText("Provider confirmation");
  fireEvent.change(confirmation, { target: { value: "Anthropic" } });
  fireEvent.click(screen.getByRole("checkbox"));
  expect(acknowledge.disabled).toBe(true);
  fireEvent.change(confirmation, { target: { value: "anthropic" } });
  expect(acknowledge.disabled).toBe(false);
  fireEvent.click(acknowledge);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(screen.queryByRole("region", { name: "Sign-in terminal" })).toBeNull();
  fireEvent.click(await screen.findByRole("button", { name: /^Sign in$/ }));
  expect(screen.getByRole("region", { name: "Sign-in terminal" })).toBeDefined();
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  expect(screen.queryByRole("region", { name: "Sign-in terminal" })).toBeNull();
});

test("US-07.3 filters foreign accounts and discards echoed API keys before query storage", async () => {
  const canary = "synthetic-fixture-value";
  let finish!: (response: Response) => void;
  const fetcher = vi.fn(async (request: Request) => {
    if (request.method === "POST")
      return new Promise<Response>((resolve) => {
        finish = resolve;
      });
    if (new URL(request.url).pathname === "/v1/organization")
      return Response.json({ unofficial_client_logins: "allowed" });
    return Response.json({
      items: [
        {
          ...subscription,
          api_key: canary,
          notice: { ...risk, ticket: canary },
          presence: [{ worker_id: worker.id, state: "signed_in", token: canary }],
        },
        { ...subscription, id: "acct_other", member_id: "mem_other", label: "Foreign account" },
      ],
    });
  });
  vi.stubGlobal("fetch", fetcher);
  const cache = mount(<AccountsSettings />, "member");
  await screen.findByText(subscription.label);
  expect(screen.queryByText("Foreign account")).toBeNull();
  expect(screen.queryByRole("switch")).toBeNull();
  expect(screen.getByText("Only owners and admins can change this setting.")).toBeDefined();
  fireEvent.click(screen.getByRole("button", { name: "Add account" }));
  const dialog = within(screen.getByRole("dialog"));
  fireEvent.change(dialog.getByLabelText("Account label"), { target: { value: "Fixture API" } });
  fireEvent.change(dialog.getByLabelText("Account type"), { target: { value: "api_key" } });
  const field = dialog.getByLabelText<HTMLInputElement>("API key");
  expect(field.type).toBe("password");
  expect(field.name).toBe("");
  fireEvent.change(field, { target: { value: canary } });
  fireEvent.click(dialog.getByRole("button", { name: "Save account" }));
  expect(field.value).toBe("");
  await waitFor(() => expect(finish).toBeTypeOf("function"));
  const post = fetcher.mock.calls.find(([request]) => request.method === "POST")?.[0];
  expect(post?.headers.get("Gremlet-Client")).toBe("web");
  expect(await post?.json()).toEqual({
    harness: "claude_code",
    kind: "api_key",
    label: "Fixture API",
    api_key: canary,
  });
  const response = Response.json({ error: canary }, { status: 400 });
  const readBody = vi.spyOn(response, "json");
  finish(response);
  expect(
    await dialog.findByText("Could not save the API key. Enter it again to retry."),
  ).toBeDefined();
  expect(readBody).not.toHaveBeenCalled();
  expect(document.body.textContent).not.toContain(canary);
  expect(JSON.stringify(cache.getQueriesData({}))).not.toContain(canary);
  expect(JSON.stringify(cache.getQueriesData({}))).not.toContain("Foreign account");
  expect(cache.getMutationCache().getAll()).toEqual([]);
});

test("US-07.4 changing the organization policy blocks an existing unofficial subscription and adding a new one", async () => {
  let policy = "allowed";
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) => {
      const path = new URL(request.url).pathname;
      if (path === "/v1/organization/settings") {
        const body = await request.json();
        expect(body).toEqual({ unofficial_client_logins: "forbidden" });
        policy = body.unofficial_client_logins;
      }
      if (path.startsWith("/v1/organization"))
        return Response.json({ unofficial_client_logins: policy });
      return Response.json({ items: [subscription] });
    }),
  );
  mount(<AccountsSettings />, "admin");
  const toggle = await screen.findByRole("switch", { name: "Allow unofficial client logins" });
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  fireEvent.click(toggle);
  await screen.findByText("Blocked by organization policy");
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  expect(screen.queryByRole("button", { name: "Read provider notice" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Add account" }));
  const dialog = within(screen.getByRole("dialog"));
  fireEvent.change(dialog.getByLabelText("Harness"), { target: { value: "oh_my_pi" } });
  expect(dialog.getByRole<HTMLOptionElement>("option", { name: "Subscription" }).disabled).toBe(
    true,
  );
  expect(dialog.getByLabelText<HTMLSelectElement>("Account type").value).toBe("api_key");
});

test("US-07.2 opens the notice after adding a subscription and refreshes after deleting it", async () => {
  let items: Schemas["Account"][] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) => {
      const path = new URL(request.url).pathname;
      if (path === "/v1/organization")
        return Response.json({ unofficial_client_logins: "allowed" });
      if (path === "/v1/accounts/delete") {
        expect(await request.json()).toEqual({ account_id: subscription.id });
        items = [];
        return Response.json(subscription);
      }
      if (request.method === "GET") return Response.json({ items });
      expect(await request.json()).toEqual({
        harness: "oh_my_pi",
        provider: "anthropic",
        kind: "subscription",
        label: subscription.label,
      });
      items = [subscription];
      return Response.json(subscription, { status: 201 });
    }),
  );
  mount(<AccountsSettings />);
  await screen.findByText("You have not added a harness account yet.");
  await screen.findByText("Allowed");
  fireEvent.click(screen.getByRole("button", { name: "Add account" }));
  const dialog = within(screen.getByRole("dialog", { name: "Add account" }));
  fireEvent.change(dialog.getByLabelText("Account label"), {
    target: { value: subscription.label },
  });
  fireEvent.change(dialog.getByLabelText("Harness"), { target: { value: "oh_my_pi" } });
  fireEvent.change(dialog.getByLabelText("Provider"), { target: { value: "anthropic" } });
  fireEvent.click(dialog.getByRole("button", { name: "Save account" }));
  const notice = await screen.findByRole("dialog", { name: "Provider risk warning" });
  expect(within(notice).getByText(risk.text)).toBeDefined();
  fireEvent.click(within(notice).getByRole("button", { name: "Cancel" }));
  fireEvent.click(screen.getByRole("button", { name: "Delete account" }));
  const deletion = within(screen.getByRole("dialog", { name: "Delete account" }));
  fireEvent.click(deletion.getByRole("button", { name: "Delete account" }));
  await screen.findByText("You have not added a harness account yet.");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});
