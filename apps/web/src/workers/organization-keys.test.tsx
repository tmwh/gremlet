// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { OrganizationKeys } from "./organization-keys";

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

test("oh-my-pi has a key row per provider, and adding or removing one names its provider", async () => {
  const writes: { path: string; body: unknown }[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const { pathname } = new URL(input.url);
    if (input.method === "POST") {
      writes.push({ path: pathname, body: await input.json() });
      return Response.json({});
    }
    if (pathname === "/v1/organization/keys")
      return Response.json({
        items: [
          {
            id: "okey_1",
            harness: "oh_my_pi",
            provider: "anthropic",
            created_by_member_id: "mem_test",
            created_at: "2026-11-24T10:00:00Z",
          },
        ],
      });
    if (pathname === "/v1/workers")
      return Response.json({
        items: [
          {
            id: "wkr_1",
            name: "atlas",
            hostname: "atlas",
            status: "online",
            revoked_at: null,
            container_runtime: true,
            harnesses: [{ harness: "oh_my_pi", versions: [] }],
          },
        ],
      });
    return Response.json({ items: [] });
  });
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <OrganizationKeys />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  const list = await screen.findByRole("list", { name: "API keys by harness" });
  expect(
    within(list)
      .getAllByRole("listitem")
      .map((row) => row.getAttribute("aria-label")),
  ).toEqual([
    "Claude Code",
    "Codex CLI",
    "oh-my-pi · Anthropic",
    "oh-my-pi · Google",
    "oh-my-pi · OpenAI",
  ]);
  const anthropic = within(within(list).getByRole("listitem", { name: "oh-my-pi · Anthropic" }));
  expect(anthropic.getByText(/^anthropic key · set by you on /)).toBeTruthy();
  expect(
    await anthropic.findByText(
      "atlas runs oh-my-pi on the organization's keys, and on this one when the team lead's model is Anthropic's.",
    ),
  ).toBeTruthy();

  const google = within(within(list).getByRole("listitem", { name: "oh-my-pi · Google" }));
  expect(google.getByText("No key")).toBeTruthy();
  fireEvent.click(google.getByRole("button", { name: "Add key" }));
  const form = await screen.findByRole("dialog", { name: "Add a Google key for oh-my-pi" });
  expect(within(form).getByText("google")).toBeTruthy();
  fireEvent.change(within(form).getByLabelText("API key"), { target: { value: "e2e-not-a-key" } });
  fireEvent.click(within(form).getByRole("button", { name: "Save key" }));
  await waitFor(() =>
    expect(writes).toContainEqual({
      path: "/v1/organization/keys",
      body: { harness: "oh_my_pi", provider: "google", api_key: "e2e-not-a-key" },
    }),
  );

  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  fireEvent.click(anthropic.getByRole("button", { name: "Remove key" }));
  const remove = await screen.findByRole("dialog", { name: "Remove key" });
  expect(remove.textContent).toContain(
    "Remove the organization's Anthropic key for oh-my-pi. Its teams whose lead's model is Anthropic's can no longer run on workers that are not signed in.",
  );
  fireEvent.click(within(remove).getByRole("button", { name: "Remove key" }));
  await waitFor(() =>
    expect(writes).toContainEqual({
      path: "/v1/organization/keys/delete",
      body: { harness: "oh_my_pi", provider: "anthropic" },
    }),
  );
});

test("a member who is not an owner or admin is told the keys are theirs to see and never asks for them", async () => {
  const paths: string[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    paths.push(new URL(input.url).pathname);
    return Response.json({ items: [] });
  });
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={{ ...session, role: "member" }}>
          <OrganizationKeys />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  expect(
    await screen.findByText("Only owners and admins see the organization's keys."),
  ).toBeTruthy();
  expect(screen.queryByRole("list", { name: "API keys by harness" })).toBeNull();
  await waitFor(() => expect(paths).toContain("/v1/workers"));
  expect(paths).not.toContain("/v1/organization/keys");
});
