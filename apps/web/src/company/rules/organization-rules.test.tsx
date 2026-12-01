// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../../api-session";
import { OrganizationRules } from "./organization-rules";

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

const version = (number: number, extra = {}) => ({
  version: number,
  description: "Write tests first",
  selector: {},
  load_mode: "always",
  enabled: true,
  body: `Body of v${number}`,
  size_bytes: 10,
  created_at: "2026-12-01T10:00:00Z",
  author_member_id: "mem_test",
  ...extra,
});

const rule = (extra = {}) => ({
  id: "rul_1",
  kind: "rule",
  owner_type: "organization",
  key: "tests-first",
  source: "platform",
  current_version: 2,
  version: version(2, { selector: { disciplines: ["engineering"] } }),
  created_at: "2026-12-01T09:00:00Z",
  updated_at: "2026-12-01T10:00:00Z",
  archived_at: null,
  ...extra,
});

function show(rules: unknown[], role: ApiSession["role"] = "owner") {
  const writes: { path: string; body: unknown }[] = [];
  const reads: string[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const url = new URL(input.url);
    if (input.method === "GET") {
      reads.push(url.pathname + url.search);
      if (url.pathname === "/v1/rules") return Response.json({ items: rules });
      if (url.pathname === "/v1/rules/rul_1")
        return Response.json({
          rule: rule(),
          version: version(Number(url.searchParams.get("version"))),
        });
      return Response.json({ items: [] });
    }
    writes.push({ path: url.pathname, body: await input.json() });
    return Response.json(rule());
  });
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={{ ...session, role }}>
          <OrganizationRules />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return { writes, reads };
}

test("lists the organization's rules with version, load mode and who they are for", async () => {
  const { reads } = show([rule()]);
  const row = (await screen.findByText("tests-first")).closest("[data-rule]") as HTMLElement;
  expect(row.textContent).toContain("v2");
  expect(row.textContent).toContain("Write tests first");
  expect(row.textContent).toContain("to disciplines: engineering");
  expect(reads.some((read) => read.includes("owner_type=organization"))).toBe(true);
});

test("says so when the organization owns no rules", async () => {
  show([]);
  expect(await screen.findByText("The organization owns no rules yet.")).toBeTruthy();
});

test("a new rule is written for the organization, not for a team", async () => {
  const { writes } = show([]);
  fireEvent.click(await screen.findByRole("button", { name: "New rule" }));
  expect(screen.getByText("Owned by the organization.")).toBeTruthy();
  expect(screen.queryByText("Who gets this")).toBeNull();
  fireEvent.change(screen.getByLabelText("Key"), { target: { value: "tests-first" } });
  fireEvent.change(screen.getByLabelText("Description"), {
    target: { value: "Write tests first" },
  });
  fireEvent.change(screen.getByLabelText("Text"), {
    target: { value: "Write the test, then the code." },
  });
  fireEvent.click(screen.getByRole("button", { name: "Save rule" }));
  await waitFor(() => expect(writes).toHaveLength(1));
  expect(writes[0]).toEqual({
    path: "/v1/rules",
    body: {
      owner_type: "organization",
      key: "tests-first",
      description: "Write tests first",
      load_mode: "always",
      selector: {},
      body: "Write the test, then the code.",
      enabled: true,
    },
  });
});

test("an existing rule shows its versions and rolls back to an earlier one", async () => {
  const { writes } = show([rule()]);
  fireEvent.click(await screen.findByText("tests-first"));
  const first = await screen.findByText("v1", { selector: "span.font-medium" });
  expect(first).toBeTruthy();
  fireEvent.click(await screen.findByRole("button", { name: "Roll back to v1" }));
  await waitFor(() => expect(writes).toHaveLength(1));
  expect(writes[0]).toEqual({ path: "/v1/rules/rul_1/rollback", body: { version: 1 } });
});

test("a member who is not an owner or admin reads the rules and its versions, and changes nothing", async () => {
  show([rule()], "member");
  expect(
    await screen.findByText("Only owners and admins can change the organization’s rules."),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "New rule" })).toBeNull();
  fireEvent.click(await screen.findByText("tests-first"));
  await screen.findByText("v1", { selector: "span.font-medium" });
  expect(screen.queryByRole("button", { name: "Save rule" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Archive" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Roll back to v1" })).toBeNull();
  expect((screen.getByLabelText("Text") as HTMLTextAreaElement).disabled).toBe(true);
});
