// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../api-session";
import type { IssueCreateInput } from "../use-issue-list";
import { NewIssueDialog, type NewIssueDraft } from "./new-issue-dialog";

const atlas = { id: "prj_atlas", name: "Atlas", key: "ATL" };
const editorial = { id: "prj_editorial", name: "Editorial", key: "EDIT" };
const management = { id: "tem_management", name: "Management", project_id: atlas.id };
const writing = { id: "tem_writing", name: "Writing", project_id: editorial.id };
const issue = { id: "iss_new", key: "ATL-27" };

function showComposer({
  draft = {},
  projects = [atlas, editorial],
  save = async (_input: IssueCreateInput) => Response.json(issue, { status: 201 }),
}: {
  draft?: NewIssueDraft;
  projects?: (typeof atlas)[];
  save?: (input: IssueCreateInput) => Promise<Response>;
} = {}) {
  const create = vi.fn(save);
  const requests: URL[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const url = new URL(input.url);
    requests.push(url);
    switch (url.pathname) {
      case `/v1/projects/${atlas.id}/intake`:
        return Response.json({ project_id: atlas.id, intake_team_id: management.id, rules: [] });
      case `/v1/projects/${editorial.id}/intake`:
        return Response.json({ project_id: editorial.id, intake_team_id: null, rules: [] });
      case "/v1/projects":
        return Response.json({ items: projects });
      case "/v1/teams":
        return Response.json({ items: [management, writing] });
      case `/v1/teams/${management.id}`:
        return Response.json(management);
      case "/v1/issues":
        return create(await input.json());
      default:
        throw new Error(`Unexpected request: ${url.pathname}`);
    }
  });
  const onCreated = vi.fn();
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider
          value={{
            origin: window.location.origin,
            organizationId: "org_test",
            memberId: "mem_test",
            credential: { kind: "cookie" },
          }}
        >
          <NewIssueDialog draft={draft} onClose={vi.fn()} onCreated={onCreated} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return { create, onCreated, requests };
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("a team draft resolves its project and the create payload uses the first line as the title", async () => {
  const { create, onCreated } = showComposer({
    draft: { teamId: management.id, text: "  Plan the release  \n\nInclude the release notes.\n" },
  });

  await screen.findByRole("button", { name: "Give to Management" });
  expect(screen.getByLabelText<HTMLSelectElement>("Project").value).toBe(atlas.id);
  expect(screen.queryByRole("option", { name: "Writing" })).toBeNull();
  fireEvent.change(screen.getByLabelText("Priority"), { target: { value: "high" } });
  fireEvent.keyDown(screen.getByLabelText("What needs doing?"), { key: "Enter", ctrlKey: true });

  await waitFor(() => expect(onCreated).toHaveBeenCalledWith(issue));
  expect(create).toHaveBeenCalledExactlyOnceWith({
    title: "Plan the release",
    description: "Include the release notes.",
    project_id: atlas.id,
    assignee_team_id: management.id,
    priority: "high",
  });
});

test("multiple projects require a selection and switching projects clears the team", async () => {
  const { create, onCreated } = showComposer({ draft: { text: "Plan the release" } });
  const submit = screen.getByRole("button", { name: "Create issue" });
  await screen.findByRole("option", { name: "Atlas" });
  fireEvent.click(submit);
  expect(screen.getByRole("alert").textContent).toBe("Choose a project.");
  expect(create).not.toHaveBeenCalled();

  const project = screen.getByLabelText("Project");
  fireEvent.change(project, { target: { value: atlas.id } });
  await screen.findByRole("option", { name: "Management" });
  fireEvent.change(screen.getByLabelText("Team"), { target: { value: management.id } });
  fireEvent.change(project, { target: { value: editorial.id } });
  await screen.findByRole("option", { name: "Writing" });
  expect(screen.queryByRole("option", { name: "Management" })).toBeNull();
  expect(screen.getByLabelText<HTMLSelectElement>("Team").value).toBe("");
  fireEvent.click(screen.getByRole("button", { name: "Create issue" }));

  await waitFor(() => expect(onCreated).toHaveBeenCalledWith(issue));
  expect(create).toHaveBeenCalledExactlyOnceWith({
    title: "Plan the release",
    project_id: editorial.id,
    priority: "medium",
  });
});

test("invalid titles do not submit and a failed create retains the draft for one retry", async () => {
  let finish!: (response: Response) => void;
  const firstRequest = new Promise<Response>((resolve) => {
    finish = resolve;
  });
  const save = vi
    .fn<(input: IssueCreateInput) => Promise<Response>>()
    .mockReturnValueOnce(firstRequest)
    .mockResolvedValueOnce(Response.json(issue, { status: 201 }));
  const { onCreated } = showComposer({ projects: [atlas], save });
  const text = screen.getByLabelText<HTMLTextAreaElement>("What needs doing?");
  await screen.findByRole("option", { name: "Atlas" });
  const submit = screen.getByRole("button", { name: "Create issue" });
  fireEvent.change(text, { target: { value: "a".repeat(501) } });
  fireEvent.click(submit);
  expect(screen.getByRole("alert").textContent).toBe(
    "Keep the first line to 500 characters or fewer.",
  );
  expect(save).not.toHaveBeenCalled();

  fireEvent.change(text, { target: { value: "Plan the release" } });
  fireEvent.click(submit);
  fireEvent.keyDown(text, { key: "Enter", metaKey: true });
  await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
  finish(Response.json({}, { status: 503 }));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "Could not create the issue. Try again.",
  );
  expect(text.value).toBe("Plan the release");
  fireEvent.click(screen.getByRole("button", { name: "Create issue" }));
  await waitFor(() => expect(onCreated).toHaveBeenCalledWith(issue));
  expect(save).toHaveBeenCalledTimes(2);
});

test("asks for a project's intake only once a project is chosen, and says the intake team passes the issue on", async () => {
  const { requests } = showComposer();
  const project = await screen.findByLabelText<HTMLSelectElement>("Project");
  await waitFor(() => expect(requests.some((url) => url.pathname === "/v1/teams")).toBe(true));
  fireEvent.change(project, { target: { value: atlas.id } });
  expect(await screen.findByRole("option", { name: "Intake decides" })).toBeTruthy();
  expect(
    await screen.findByText("Nobody is picked. Management, the intake team, passes it on."),
  ).toBeTruthy();
  const emptyProject = requests.filter(
    (url) => url.searchParams.has("project_id") && !url.searchParams.get("project_id"),
  );
  expect(emptyProject).toEqual([]);
  expect(requests.map((url) => url.pathname)).not.toContain("/v1/projects//intake");
});
