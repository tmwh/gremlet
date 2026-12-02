// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { messages } from "../locales/en/messages.po";
import { PasswordResetPage } from "./reset-page";

vi.mock("../theme-menu", () => ({ ThemeMenu: () => null }));

const token = "gremlet_reset_abc123";

function answer(status: number, body?: unknown) {
  return new Response(body === undefined ? null : JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

function mount(handler: (url: string, body: unknown) => Response) {
  const calls: { url: string; body: unknown }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const body = init?.body ? JSON.parse(String(init.body)) : undefined;
      calls.push({ url, body });
      return handler(url, body);
    }),
  );
  const i18n = setupI18n({ locale: "en", messages: { en: messages } });
  return {
    calls,
    ...render(
      <I18nProvider i18n={i18n}>
        <PasswordResetPage />
      </I18nProvider>,
    ),
  };
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.location.hash = "";
});

test("a working link asks for a new password and says when it is set", async () => {
  window.location.hash = `#${token}`;
  const { calls } = mount((url) =>
    url.endsWith("/v1/password-reset/lookup")
      ? answer(200, { email: "wen@example.test", expires_at: new Date().toISOString() })
      : answer(204),
  );
  expect(await screen.findByLabelText("New password")).toBeTruthy();
  expect(screen.getByText(/The link works once/)).toBeTruthy();
  expect(calls[0]?.body).toEqual({ token });
  expect(screen.queryByText(/wen@example.test/)).toBeNull();
  fireEvent.change(screen.getByLabelText("New password"), {
    target: { value: "a long enough password" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Set password" }));
  expect(await screen.findByText("Your password is changed")).toBeTruthy();
  expect(calls[1]?.url).toContain("/v1/password-reset");
  expect(calls[1]?.body).toEqual({ token, password: "a long enough password" });
});

test("a link that is unknown, used or run out gets the one page, and so does a missing one", async () => {
  window.location.hash = `#${token}`;
  mount(() => answer(404));
  expect(await screen.findByText("This link does not work")).toBeTruthy();
  cleanup();
  window.location.hash = "";
  mount(() => answer(200, {}));
  expect(await screen.findByText("This link does not work")).toBeTruthy();
});

test("a short password is refused under the field and too many attempts says so", async () => {
  window.location.hash = `#${token}`;
  let attempts = 0;
  mount((url) => {
    if (url.endsWith("/lookup")) return answer(200, { email: "a@b.test", expires_at: "" });
    attempts += 1;
    return attempts === 1 ? answer(400) : answer(429);
  });
  fireEvent.change(await screen.findByLabelText("New password"), { target: { value: "short" } });
  fireEvent.click(screen.getByRole("button", { name: "Set password" }));
  expect(await screen.findByText("Use at least 10 characters.")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("New password"), {
    target: { value: "a long enough password" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Set password" }));
  await waitFor(() => expect(screen.getByText(/Too many attempts/)).toBeTruthy());
});
