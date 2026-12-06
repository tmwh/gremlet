// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { RecoveryCard } from "./recovery";

afterEach(cleanup);

const SAID =
  "The run's worker has been away longer than its pool's grace period. If it is gone, end the run now with run.force_end.";

const waiting = {
  run_id: "run_1",
  issue_id: "iss_1",
  key: "FAN-12",
  title: "Ship the export",
  state: "running",
  said: SAID,
};

const calls: { method: string; path: string; body?: unknown }[] = [];
let items = [waiting];
let forceEndFails = false;

const client = {
  GET: async (path: string) => {
    calls.push({ method: "GET", path });
    if (path === "/v1/recoveries") return { data: { items }, response: { ok: true } };
    return { data: null, response: { ok: false } };
  },
  POST: async (path: string, init?: { body?: unknown }) => {
    calls.push({ method: "POST", path, body: init?.body });
    return forceEndFails
      ? {
          error: { detail: "Only a member who may stop the run may end it." },
          response: { ok: false },
        }
      : { data: {}, response: { ok: true } };
  },
};

vi.mock("../queries", () => ({
  useCompany: () => ({
    scope: "test",
    key: (...parts: unknown[]) => ["test", ...parts],
    request: () => ({ client, header: {} }),
  }),
}));

vi.mock("@tanstack/react-router", () => ({
  Link: ({ children }: { children?: React.ReactNode }) => <a href="#issue">{children}</a>,
}));

const i18n = setupI18n({ locale: "en", messages: { en: {} } });

const show = () => {
  const onEnded = vi.fn();
  render(
    <I18nProvider i18n={i18n}>
      <QueryClientProvider
        client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
      >
        <RecoveryCard onEnded={onEnded} />
      </QueryClientProvider>
    </I18nProvider>,
  );
  return onEnded;
};

test("one read of the runs that need recovery, nothing else", async () => {
  calls.length = 0;
  items = [waiting];
  forceEndFails = false;
  show();
  expect(await screen.findByText(SAID)).toBeTruthy();
  expect(calls.map((call) => call.path)).toEqual(["/v1/recoveries"]);
});

test("no run needs recovery, no card", async () => {
  items = [];
  show();
  await waitFor(() => expect(calls.some((call) => call.path === "/v1/recoveries")).toBe(true));
  expect(document.querySelector("[data-recovery-card]")).toBeNull();
});

test("the card names the issue, says what the platform said, and offers to end the run", async () => {
  items = [waiting];
  show();
  expect(await screen.findByText("A run needs recovery")).toBeTruthy();
  expect(screen.getByText("FAN-12")).toBeTruthy();
  expect(screen.getByText("Ship the export")).toBeTruthy();
  expect(screen.getByText(SAID)).toBeTruthy();
  expect(document.querySelector("[data-recovery-end]")).toBeTruthy();
});

test("ending the run calls force_end for that run and tells the caller to refresh", async () => {
  calls.length = 0;
  items = [waiting];
  forceEndFails = false;
  const onEnded = show();
  fireEvent.click(await screen.findByRole("button", { name: "End the run now" }));
  await waitFor(() => expect(onEnded).toHaveBeenCalled());
  const posted = calls.find((call) => call.method === "POST");
  expect(posted?.path).toBe("/v1/runs/{run_id}/force_end");
  expect(posted?.body).toEqual({});
});

test("a reader the server refuses sees why, and the card stays", async () => {
  items = [waiting];
  forceEndFails = true;
  const onEnded = show();
  fireEvent.click(await screen.findByRole("button", { name: "End the run now" }));
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("may stop the run");
  expect(onEnded).not.toHaveBeenCalled();
  forceEndFails = false;
});
