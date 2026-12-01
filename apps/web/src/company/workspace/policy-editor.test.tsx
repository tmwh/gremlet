// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { PolicyEditor } from "./policy-editor";
import type { ResolvedWorkspacePolicy, WorkspacePolicy } from "./queries";

const { save, clear, setPolicy, clearPolicy } = vi.hoisted(() => {
  const save = vi.fn();
  const clear = vi.fn();
  return {
    save,
    clear,
    setPolicy: vi.fn(() => ({ mutateAsync: save, isPending: false })),
    clearPolicy: vi.fn(() => ({ mutateAsync: clear, isPending: false })),
  };
});
vi.mock("./queries", () => ({
  useSetWorkspacePolicy: setPolicy,
  useClearWorkspacePolicy: clearPolicy,
}));

const projectId = "prj_1";
const scope = { team_id: "tea_1" };
const repositoryUrl = "https://example.test/repo.git?tracking=ignored";
const repositoryName = "example.test/repo.git";
const resolved: ResolvedWorkspacePolicy = {
  project_id: projectId,
  team_id: scope.team_id,
  mode: { value: "worktree", source: "default" },
  max_workspaces: { value: 7, source: "project" },
  disk_budget_bytes: { value: null, source: "default" },
  after_issue: { value: "remove", source: "default" },
  keep_warm: { value: 0, source: "default" },
  ignored_files: { value: "keep", source: "default" },
  max_cold_wait_seconds: { value: 600, source: "worker" },
  repositories: [
    {
      repository_id: "rep_1",
      remote_url: repositoryUrl,
      fetch: { value: "blobless", source: "default" },
      sparse_paths: [
        { path: "apps/web", source: "project" },
        { path: "docs", source: "team" },
      ],
    },
  ],
};

const stored = {
  project_id: projectId,
  team_id: scope.team_id,
  scope: "team",
  updated_at: "2026-12-01T00:00:00Z",
  settings: {
    fetch: "shallow",
    fetch_depth: 17,
    ignored_files: "clean",
    max_workspaces: 5,
    sparse_paths: ["docs"],
    repositories: [
      {
        repository_id: "rep_1",
        fetch: "shallow",
        fetch_depth: 23,
        sparse_paths: ["packages/ui"],
      },
    ],
  },
} satisfies WorkspacePolicy;

function showPolicy(props: Partial<Parameters<typeof PolicyEditor>[0]> = {}) {
  const i18n = setupI18n({ locale: "en", messages: { en: {} } });
  return render(
    <I18nProvider i18n={i18n}>
      <PolicyEditor projectId={projectId} scope={scope} resolved={resolved} canEdit {...props} />
    </I18nProvider>,
  );
}

function submit() {
  fireEvent.click(screen.getByRole("button", { name: "Save workspace policy" }));
}

beforeEach(() => {
  vi.clearAllMocks();
  save.mockResolvedValue(undefined);
  clear.mockResolvedValue(undefined);
});
afterEach(cleanup);

test("US-08.2 saves named scope paths without copying effective defaults or inherited values", async () => {
  showPolicy();
  const mode = screen.getByRole("button", { name: "A worktree per issue" });
  expect(mode.getAttribute("aria-pressed")).toBe("true");
  expect((screen.getByLabelText("Most workspaces") as HTMLInputElement).value).toBe("");
  fireEvent.change(screen.getByLabelText("Paths", { exact: true }), {
    target: { value: "packages/ui/\npackages/ui\n" },
  });
  submit();
  await waitFor(() =>
    expect(save).toHaveBeenCalledExactlyOnceWith({ sparse_paths: ["packages/ui"] }),
  );
  expect(setPolicy).toHaveBeenCalledWith(projectId, scope);
  expect((await screen.findByRole("status")).textContent).toBe("Workspace policy updated.");
});

test("full-replacement writes preserve unrelated stored fields and clearing a field restores inheritance", async () => {
  showPolicy({ stored });
  fireEvent.change(screen.getByLabelText("Most workspaces"), { target: { value: "" } });
  submit();
  await waitFor(() =>
    expect(save).toHaveBeenCalledExactlyOnceWith({
      fetch: "shallow",
      fetch_depth: 17,
      ignored_files: "clean",
      sparse_paths: ["docs"],
      repositories: stored.settings.repositories,
    }),
  );
  await screen.findByRole("status");
});

test("editing one repository keeps the scope fetch and drops only the replaced repository’s shallow depth", async () => {
  showPolicy({ stored });
  fireEvent.click(screen.getByText(repositoryName));
  fireEvent.change(screen.getByLabelText(`What is fetched for ${repositoryName}`), {
    target: { value: "full" },
  });
  submit();
  await waitFor(() =>
    expect(save).toHaveBeenCalledExactlyOnceWith({
      ...stored.settings,
      repositories: [{ repository_id: "rep_1", fetch: "full", sparse_paths: ["packages/ui"] }],
    }),
  );
  await screen.findByRole("status");
});

test("changing the scope fetch drops only its own shallow depth", async () => {
  showPolicy({ stored });
  fireEvent.change(screen.getByLabelText("What is fetched", { exact: true }), {
    target: { value: "blobless" },
  });
  submit();
  await waitFor(() =>
    expect(save).toHaveBeenCalledExactlyOnceWith({
      fetch: "blobless",
      ignored_files: "clean",
      max_workspaces: 5,
      sparse_paths: ["docs"],
      repositories: stored.settings.repositories,
    }),
  );
  await screen.findByRole("status");
});

test("an unrelated edit cannot clobber a saved byte count outside JavaScript’s safe range", async () => {
  showPolicy({
    stored: {
      ...stored,
      settings: { ...stored.settings, disk_budget_bytes: Number.MAX_SAFE_INTEGER + 1 },
    },
  });
  fireEvent.change(screen.getByLabelText("Most workspaces"), { target: { value: "9" } });
  submit();
  expect(screen.getByRole("alert").textContent).toContain("cannot be saved exactly");
  expect(save).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Clear stored disk budget" }));
  submit();
  await waitFor(() =>
    expect(save).toHaveBeenCalledExactlyOnceWith({ ...stored.settings, max_workspaces: 9 }),
  );
  await screen.findByRole("status");
});

test("validates whole-number limits and saves GB as exact bytes, including zero for keep warm", async () => {
  showPolicy();
  const max = screen.getByLabelText("Most workspaces");
  fireEvent.change(max, { target: { value: "10001" } });
  submit();
  expect(screen.getByRole("alert").textContent).toContain("whole number between 1 and 10000");
  expect(save).not.toHaveBeenCalled();
  fireEvent.change(max, { target: { value: "2" } });
  const disk = screen.getByLabelText("Disk budget in GB");
  fireEvent.change(disk, { target: { value: "9007199.254740992" } });
  submit();
  expect(screen.getByRole("alert").textContent).toContain("positive disk budget");
  expect(save).not.toHaveBeenCalled();
  fireEvent.change(disk, { target: { value: "0.000000001" } });
  fireEvent.change(screen.getByLabelText("When an issue closes"), {
    target: { value: "keep_warm" },
  });
  fireEvent.change(screen.getByLabelText("Workspaces to keep warm"), { target: { value: "0" } });
  submit();
  await waitFor(() =>
    expect(save).toHaveBeenCalledExactlyOnceWith({
      max_workspaces: 2,
      disk_budget_bytes: 1,
      after_issue: "keep_warm",
      keep_warm: 0,
    }),
  );
  await screen.findByRole("status");
});

test("US-19.3 exposes unsupported modes and shallow fetch but cannot select them", () => {
  showPolicy();
  for (const name of [
    "A clone per issue, in a container",
    "One shared checkout",
    "A member’s existing checkout",
  ]) {
    expect((screen.getByRole("button", { name }) as HTMLButtonElement).disabled).toBe(true);
  }
  const fetch = screen.getByRole("combobox", { name: "What is fetched" });
  expect((fetch as HTMLSelectElement).value).toBe("");
  expect(
    (within(fetch).getByRole("option", { name: "Recent history only" }) as HTMLOptionElement)
      .disabled,
  ).toBe(true);
});

test("clears only the selected override after confirmation", async () => {
  const onSaved = vi.fn();
  showPolicy({ stored, onSaved });
  fireEvent.click(screen.getByRole("button", { name: "Clear override" }));
  expect(clear).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(clear).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Clear override" }));
  fireEvent.click(screen.getByRole("button", { name: "Confirm clear" }));
  await waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
  expect(clear).toHaveBeenCalledExactlyOnceWith();
  expect(clearPolicy).toHaveBeenCalledWith(projectId, scope);
  expect(save).not.toHaveBeenCalled();
});

test("read-only policy shows per-repository values and source chips without mounting mutations", () => {
  showPolicy({ canEdit: false, stored });
  expect(screen.getByText("600 seconds")).toBeTruthy();
  expect(screen.getByText("Worker")).toBeTruthy();
  expect(screen.getByText("History without old file contents")).toBeTruthy();
  expect(screen.getByText("apps/web").parentElement?.textContent).toBe("apps/webProject");
  expect(screen.getByText("docs").parentElement?.textContent).toBe("docsTeam");
  expect(screen.getByRole("heading", { name: "Unavailable checkout modes" })).toBeTruthy();
  expect(screen.getByText("One shared checkout")).toBeTruthy();
  expect(screen.queryByRole("button")).toBeNull();
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(setPolicy).not.toHaveBeenCalled();
  expect(clearPolicy).not.toHaveBeenCalled();
});
