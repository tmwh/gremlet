// @vitest-environment jsdom
import { ThemeProvider } from "@gremlet/ui/gremlet/theme-provider";
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { messages } from "../locales/en/messages.po";
import type { Issue } from "../use-issue-list";
import { CommandPalette } from "./command-palette";

vi.mock("@tanstack/react-router", () => ({ useNavigate: () => vi.fn() }));

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_00000000000000000000000000000001",
  memberId: "mem_00000000000000000000000000000001",
  credential: { kind: "cookie" },
};

const recent: Issue = {
  id: "iss_00000000000000000000000000000001",
  key: "OPS-20",
  number: 20,
  project_id: "prj_00000000000000000000000000000001",
  title: "Cut the release",
  description: "",
  status: "todo",
  status_type: "open",
  priority: "none",
  labels: [],
  relations: [],
  responsible_member_id: session.memberId,
  unread_comments: 0,
  unread_mentions: 0,
  needs_recovery: false,
  created_at: "2026-12-01T00:00:00Z",
  updated_at: "2026-12-01T00:00:00Z",
};

const older: Issue = {
  ...recent,
  id: "iss_00000000000000000000000000000002",
  key: "OPS-7",
  number: 7,
  title: "Prepare the previous release",
};

function openPalette() {
  const paths: string[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn<typeof fetch>().mockImplementation(async (input) => {
      const url = new URL(input instanceof Request ? input.url : String(input));
      paths.push(url.pathname + url.search);
      switch (url.pathname) {
        case "/v1/issues":
          return Response.json({ items: [recent], next_cursor: "next-page" });
        case "/v1/issues/OLD-7":
          return Response.json(older);
        default:
          return Response.json({ items: [] });
      }
    }),
  );
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  }));
  const onNewIssue = vi.fn();
  const onSelectIssue = vi.fn();
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: messages } })}>
      <ThemeProvider>
        <QueryClientProvider client={new QueryClient()}>
          <ApiSessionContext.Provider value={session}>
            <CommandPalette onClose={vi.fn()} {...{ onNewIssue, onSelectIssue }} />
          </ApiSessionContext.Provider>
        </QueryClientProvider>
      </ThemeProvider>
    </I18nProvider>,
  );
  return { paths, onNewIssue, onSelectIssue, input: screen.getByRole("combobox") };
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("searches recent titles locally and resolves a historical key outside the first page", async () => {
  const { paths, onSelectIssue, input } = openPalette();
  fireEvent.change(input, { target: { value: "cut the release" } });
  const local = await screen.findByRole("option", { name: /Cut the release\s*OPS-20/ });
  expect(input.getAttribute("aria-activedescendant")).toBe(local.id);
  expect(paths.filter((path) => path.startsWith("/v1/issues"))).toEqual(["/v1/issues"]);
  fireEvent.change(input, { target: { value: "old-7" } });
  const exact = await screen.findByRole("option", { name: /Prepare the previous release\s*OPS-7/ });
  expect(input.getAttribute("aria-activedescendant")).toBe(exact.id);
  expect(paths.filter((path) => path.startsWith("/v1/issues"))).toEqual([
    "/v1/issues",
    "/v1/issues/OLD-7",
  ]);
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onSelectIssue).toHaveBeenCalledWith(older);
});

test("US-12.1 hands an unmatched sentence to the composer on Enter", async () => {
  const { onNewIssue, input } = openPalette();
  const sentence = "Organize next month's releases";
  fireEvent.change(input, { target: { value: sentence } });
  const result = await screen.findByRole("option", { name: `New issue: ${sentence}` });
  expect(input.getAttribute("aria-activedescendant")).toBe(result.id);
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onNewIssue).toHaveBeenCalledWith(sentence);
});
