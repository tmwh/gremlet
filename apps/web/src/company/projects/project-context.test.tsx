// @vitest-environment jsdom
import type { components } from "@gremlet/api-client";
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../../api-session";
import { ProjectContext } from "./project-context";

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

const project = (instructions: string) =>
  ({
    id: "prj_1",
    name: "Shop",
    instructions,
    archived_at: null,
  }) as components["schemas"]["Project"];

const rule = {
  id: "rul_1",
  kind: "rule",
  owner_type: "project",
  key: "review-first",
  source: "platform",
  current_version: 1,
  version: {
    version: 1,
    description: "Review before merging",
    selector: {},
    load_mode: "always",
    enabled: true,
    body: "Get a review.",
    size_bytes: 13,
    created_at: "2026-12-01T10:00:00Z",
    author_member_id: "mem_test",
  },
  created_at: "2026-12-01T09:00:00Z",
  updated_at: "2026-12-01T10:00:00Z",
  archived_at: null,
};

function show(instructions: string, role: ApiSession["role"] = "owner", rules: unknown[] = [rule]) {
  const writes: { path: string; body: unknown }[] = [];
  const reads: string[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const url = new URL(input.url);
    if (input.method === "GET") {
      reads.push(url.pathname + url.search);
      return Response.json({ items: rules });
    }
    writes.push({ path: url.pathname, body: await input.json() });
    return Response.json(rule);
  });
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={{ ...session, role }}>
          <ProjectContext project={project(instructions)} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return { writes, reads };
}

test("shows the project's instructions rendered, and the rules the project owns", async () => {
  const { reads } = show("# Ship small\n\nOne change per pull request.");
  expect(await screen.findByRole("heading", { name: "Ship small" })).toBeTruthy();
  expect(screen.getByText("One change per pull request.")).toBeTruthy();
  expect(await screen.findByText("review-first")).toBeTruthy();
  expect(
    reads.some((read) => read.includes("owner_type=project") && read.includes("project_id=prj_1")),
  ).toBe(true);
});

test("says so when the project has no instructions and no rules", async () => {
  show("", "owner", []);
  expect(await screen.findByText("The project has no instructions yet.")).toBeTruthy();
  expect(await screen.findByText("The project owns no rules yet.")).toBeTruthy();
});

test("an owner edits the instructions and the project is updated with them", async () => {
  const { writes } = show("Old text.");
  fireEvent.click(await screen.findByRole("button", { name: "Edit instructions" }));
  fireEvent.change(screen.getByLabelText("Instructions, in Markdown"), {
    target: { value: "New text." },
  });
  fireEvent.click(screen.getByRole("button", { name: "Save instructions" }));
  await waitFor(() => expect(writes).toHaveLength(1));
  expect(writes[0]).toEqual({
    path: "/v1/projects/prj_1/update",
    body: { instructions: "New text." },
  });
});

test("a new rule is written for the project", async () => {
  const { writes } = show("", "owner", []);
  fireEvent.click(await screen.findByRole("button", { name: "New rule" }));
  expect(screen.getByText("Owned by this project.")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Key"), { target: { value: "review-first" } });
  fireEvent.change(screen.getByLabelText("Description"), { target: { value: "Review first" } });
  fireEvent.change(screen.getByLabelText("Text"), { target: { value: "Get a review." } });
  fireEvent.click(screen.getByRole("button", { name: "Save rule" }));
  await waitFor(() => expect(writes).toHaveLength(1));
  expect(writes[0]?.body).toMatchObject({ owner_type: "project", project_id: "prj_1" });
});

test("a member who is not an owner or admin reads and changes nothing", async () => {
  show("Read me.", "member");
  expect(await screen.findByText("Read me.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Edit instructions" })).toBeNull();
  expect(screen.queryByRole("button", { name: "New rule" })).toBeNull();
  expect(
    await screen.findByText("Only owners and admins can change the project’s rules."),
  ).toBeTruthy();
});
