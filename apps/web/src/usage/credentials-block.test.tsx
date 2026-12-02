// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { CredentialsBlock } from "./credentials-block";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_me",
  credential: { kind: "cookie" },
  role: "owner",
};

const sum = (key: string, extra = {}) => ({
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

const login = (id: string, worker: string, limits: unknown[] = []) => ({
  id,
  worker_id: worker,
  harness: "claude_code",
  provider: "anthropic",
  state: "signed_in",
  acknowledged: true,
  blocked: null,
  chosen: true,
  limits,
});

const worker = (id: string, name: string, owner: string | null) => ({
  id,
  name,
  owner_member_id: owner,
  harnesses: [],
});

function show(role: ApiSession["role"]) {
  const reads: string[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const url = new URL(input.url);
    reads.push(url.pathname + url.search);
    if (url.pathname === "/v1/usage")
      return Response.json({
        group_by: "account",
        items: [
          sum("acct_mine"),
          sum("acct_theirs"),
          sum("okey_1"),
          sum("acct_gone"),
          sum("acct_shared"),
        ],
      });
    if (url.pathname === "/v1/workers")
      return Response.json({
        items: [
          worker("wkr_mine", "my-mac", "mem_me"),
          worker("wkr_theirs", "their-box", "mem_you"),
          worker("wkr_shared", "shared-box", null),
        ],
        next_cursor: null,
      });
    if (url.pathname === "/v1/workers/logins") {
      const only = url.searchParams.get("worker_id");
      const all = [
        login("acct_mine", "wkr_mine", [
          {
            window: "five_hour",
            used_fraction: 0.42,
            resets_at: "2026-12-02T15:00:00Z",
            observed_at: "2026-12-02T10:00:00Z",
            source: "account_status",
          },
          {
            window: "weekly",
            used_fraction: 1,
            limited_until: "2026-12-05T00:00:00Z",
            observed_at: "2026-12-02T10:00:00Z",
            source: "account_status",
          },
        ]),
        login("acct_theirs", "wkr_theirs"),
        login("acct_shared", "wkr_shared"),
      ];
      return Response.json({ items: only ? all.filter((entry) => entry.worker_id === only) : all });
    }
    if (url.pathname === "/v1/organization/keys")
      return Response.json({ items: [{ id: "okey_1", harness: "codex", provider: "openai" }] });
    return Response.json({ items: [] });
  });
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={{ ...session, role }}>
          <CredentialsBlock from="2026-11-30T00:00:00.000Z" />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return reads;
}

test("an owner sees every login and key that paid, a removed login, and each limit window as its own bar", async () => {
  show("owner");
  const mine = (await screen.findByText(/Claude Code · Anthropic on my-mac/)).closest(
    "[data-credential]",
  ) as HTMLElement;
  expect(mine.querySelectorAll("[data-limit-window]")).toHaveLength(2);
  expect(mine.querySelector("[data-limit-window=five_hour]")?.textContent).toContain("42% used");
  expect(mine.querySelector("[data-limit-window=weekly]")?.textContent).toContain(
    "At its limit until",
  );
  expect(screen.getByText(/Claude Code · Anthropic on their-box/)).toBeTruthy();
  expect(screen.getByText("OpenAI key for Codex CLI")).toBeTruthy();
  expect(screen.getByText("A removed login")).toBeTruthy();
  expect(screen.getAllByText("No limit reported").length).toBeGreaterThanOrEqual(2);
});

test("a member sees the logins of their own and the shared workers, asks for no key, and the rest is one row", async () => {
  const reads = show("member");
  await screen.findByText(/Claude Code · Anthropic on my-mac/);
  expect(screen.getByText(/Claude Code · Anthropic on shared-box/)).toBeTruthy();
  expect(screen.queryByText(/their-box/)).toBeNull();
  expect(screen.queryByText("OpenAI key for Codex CLI")).toBeNull();
  expect(screen.queryByText("A removed login")).toBeNull();
  const other = screen.getByText("Other credentials").closest("[data-credential]") as HTMLElement;
  expect(other.textContent).toContain("$4.50");
  expect(reads.some((read) => read.startsWith("/v1/organization/keys"))).toBe(false);
  expect(reads).toContain("/v1/workers/logins?worker_id=wkr_mine");
  expect(reads).toContain("/v1/workers/logins?worker_id=wkr_shared");
  expect(reads).not.toContain("/v1/workers/logins");
});
