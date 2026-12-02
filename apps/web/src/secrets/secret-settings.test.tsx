// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { SecretSettings } from "./secret-settings";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("clears the field before the write finishes and discards echoed values on failure and list", async () => {
  const canary = "synthetic-test-value";
  let finish!: (response: Response) => void;
  const fetcher = vi.fn(async (request: Request) => {
    if (request.method === "POST")
      return new Promise<Response>((resolve) => {
        finish = resolve;
      });
    return Response.json({
      items: [
        {
          id: "sec_test",
          name: "TEST_VARIABLE",
          updated_at: "2026-12-01T00:00:00Z",
          value: canary,
        },
      ],
    });
  });
  vi.stubGlobal("fetch", fetcher);
  const cache = new QueryClient();
  const session: ApiSession = {
    origin: window.location.origin,
    organizationId: "org_test",
    memberId: "mem_test",
    credential: { kind: "cookie" },
    role: "admin",
  };
  const i18n = setupI18n({ locale: "en", messages: { en: {} } });
  render(
    <I18nProvider i18n={i18n}>
      <QueryClientProvider client={cache}>
        <ApiSessionContext.Provider value={session}>
          <SecretSettings scope={{ kind: "project", id: "prj_test" }} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Replace TEST_VARIABLE" }));
  const field = screen.getByLabelText<HTMLInputElement>("Secret value");
  expect(field.type).toBe("password");
  expect(field.name).toBe("");
  expect(field.value).toBe("");
  fireEvent.change(field, { target: { value: canary } });
  fireEvent.click(screen.getByRole("button", { name: "Save secret" }));
  expect(field.value).toBe("");
  await waitFor(() => expect(fetcher).toHaveBeenCalledTimes(2));
  const [request] = fetcher.mock.calls[1] ?? [];
  expect(request?.url).toBe(`${session.origin}/v1/secrets`);
  expect(await request?.json()).toEqual({
    project_id: "prj_test",
    name: "TEST_VARIABLE",
    value: canary,
  });
  finish(Response.json({ message: canary }, { status: 400 }));
  expect((await screen.findByRole("alert")).textContent).toContain("Enter the value again");
  expect(document.body.textContent).not.toContain(canary);
  expect(JSON.stringify(cache.getQueriesData({}))).not.toContain(canary);
  expect(cache.getMutationCache().getAll()).toEqual([]);
});

test("SEC-1 says a printed value can enter the transcript and to use scoped, revocable credentials", async () => {
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => Response.json({ items: [] })),
  );
  const session: ApiSession = {
    origin: window.location.origin,
    organizationId: "org_test",
    memberId: "mem_test",
    credential: { kind: "cookie" },
    role: "admin",
  };
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <SecretSettings scope={{ kind: "project", id: "prj_test" }} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  expect(await screen.findByText(/A value a program prints can enter the transcript/)).toBeTruthy();
  expect(screen.getByText(/Use scoped, revocable credentials/)).toBeTruthy();
});
