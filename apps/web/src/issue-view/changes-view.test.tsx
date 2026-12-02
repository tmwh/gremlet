// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type {
  ChangeDiff,
  ChangeDocument,
  ChangedFile,
  ChangesReport,
  RepositoryChanges,
} from "./changes-model";
import { changedFileCount, firstScope } from "./changes-model";
import { ChangesView } from "./changes-view";

afterEach(cleanup);

const i18n = setupI18n({ locale: "en", messages: { en: {} } });

const file = (path: string, extra: Partial<ChangedFile> = {}): ChangedFile => ({
  path,
  old_path: null,
  status: "modified",
  additions: 2,
  deletions: 1,
  binary: false,
  diff: "stored",
  diff_bytes: 120,
  ...extra,
});

const repository = (extra: Partial<RepositoryChanges> = {}): RepositoryChanges => ({
  repository_id: "rep_1",
  remote_url: "https://github.com/acme/app.git",
  path: "",
  branch: "gremlet/grm-142",
  base_ref: "main",
  base_sha: "a".repeat(40),
  head_sha: "b".repeat(40),
  pushed_sha: null,
  commits: [
    {
      sha: "b".repeat(40),
      author_name: "Rivet",
      author_email: "rivet@example.com",
      authored_at: "2026-12-01T10:00:00Z",
      subject: "Add the pairing code",
      run_id: "run_2",
    },
  ],
  commits_truncated: false,
  committed: [file("src/a.rs")],
  uncommitted: [],
  files_truncated: false,
  ...extra,
});

const report = (extra: Partial<ChangesReport> = {}): ChangesReport => ({
  issue_id: "iss_1",
  run_id: "run_2",
  attempt: 1,
  reported_at: "2026-12-01T17:02:11Z",
  worker_id: "wkr_1",
  workspace: "held",
  reports: [
    { run_id: "run_2", attempt: 1, reported_at: "2026-12-01T17:02:11Z" },
    { run_id: "run_1", attempt: 1, reported_at: "2026-12-01T12:00:00Z" },
  ],
  repositories: [repository()],
  ...extra,
});

const patch = [
  "diff --git a/src/a.rs b/src/a.rs",
  "index 1111111..2222222 100644",
  "--- a/src/a.rs",
  "+++ b/src/a.rs",
  "@@ -10,3 +10,4 @@ fn pair()",
  " keep",
  "-old",
  "+new",
  "+extra",
].join("\n");

const stored = (path: string): ChangeDiff => ({
  path,
  old_path: null,
  scope: "committed",
  status: "modified",
  binary: false,
  state: "stored",
  size_bytes: patch.length,
  limit_bytes: 262144,
  diff: patch,
});

const show = (
  value: ChangesReport,
  props: {
    load?: (request: { path: string }) => Promise<ChangeDiff>;
    workerOffline?: boolean;
  } = {},
) =>
  render(
    <I18nProvider i18n={i18n}>
      <QueryClientProvider client={new QueryClient()}>
        <ChangesView
          report={value}
          load={props.load ?? (async ({ path }) => stored(path))}
          workerName="mira-mbp"
          workerOffline={props.workerOffline}
          onRun={() => {}}
        />
      </QueryClientProvider>
    </I18nProvider>,
  );

test("no run has reported yet", () => {
  show(report({ run_id: null, reports: [], repositories: [] }));
  expect(screen.getByText(/No run has finished yet/)).toBeTruthy();
});

test("a repository with nothing changed says so", () => {
  show(report({ repositories: [repository({ commits: [], committed: [] })] }));
  expect(screen.getByText("Nothing has changed here yet.")).toBeTruthy();
});

test("a committed file opens as a diff with line numbers parsed from git's output", async () => {
  const load = vi.fn(async ({ path }: { path: string }) => stored(path));
  show(report(), { load });
  expect(screen.getByText("acme/app")).toBeTruthy();
  expect(screen.getByText("Not pushed")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /src\/a\.rs/ }));
  await waitFor(() => expect(document.querySelectorAll("[data-diff-line]")).toHaveLength(4));
  expect(load).toHaveBeenCalledWith(
    expect.objectContaining({ scope: "committed", runId: "run_2" }),
  );
  expect(document.querySelector('[data-diff-line="add"]')?.textContent).toContain("new");
  expect(screen.getByText("fn pair()")).toBeTruthy();
});

test("only uncommitted changes open on the uncommitted scope", () => {
  const only = repository({
    committed: [],
    commits: [],
    uncommitted: [file("notes.md", { status: "untracked" })],
  });
  expect(firstScope(only)).toBe("uncommitted");
  show(report({ repositories: [only] }));
  expect(screen.getByText("new, not tracked")).toBeTruthy();
  expect(changedFileCount(report({ repositories: [only] }))).toBe(1);
});

test("a diff over the limit, one not stored and a binary file show a reason and fetch nothing", () => {
  const load = vi.fn();
  show(
    report({
      repositories: [
        repository({
          committed: [
            file("big.sql", { diff: "too_large", diff_bytes: 900 * 1024 }),
            file("late.ts", { diff: "not_stored", diff_bytes: null }),
            file("logo.png", { binary: true, additions: null, deletions: null, diff: "binary" }),
          ],
        }),
      ],
    }),
    { load },
  );
  for (const name of ["big.sql", "late.ts", "logo.png"])
    fireEvent.click(screen.getByRole("button", { name: new RegExp(name.replace(".", "\\.")) }));
  expect(screen.getByText(/900 KiB, over the 256 KiB limit/)).toBeTruthy();
  expect(screen.getByText(/report reached its size limit/)).toBeTruthy();
  expect(screen.getByText(/A binary file/)).toBeTruthy();
  expect(load).not.toHaveBeenCalled();
});

test("a diff that fails to load says so", async () => {
  show(report(), { load: async () => Promise.reject(new Error("boom")) });
  fireEvent.click(screen.getByRole("button", { name: /src\/a\.rs/ }));
  expect(await screen.findByText("Could not load this diff.")).toBeTruthy();
});

test("an offline worker, a held workspace and a released one each explain the report", () => {
  const { unmount } = show(report(), { workerOffline: true });
  expect(screen.getByText(/mira-mbp is offline/)).toBeTruthy();
  unmount();
  const held = show(report());
  expect(screen.getByText(/New edits appear here when the next run ends/)).toBeTruthy();
  held.unmount();
  show(report({ workspace: "released" }));
  expect(screen.getByText(/workspace is released/)).toBeTruthy();
});

test("a branch that was pushed to an older head says that not all commits are pushed", () => {
  show(report({ repositories: [repository({ pushed_sha: "c".repeat(40) })] }));
  expect(screen.getByText("Not all commits are pushed")).toBeTruthy();
});

test("one file and one commit read in the singular, several in the plural", () => {
  const { unmount } = show(report());
  expect(screen.getByText("1 file changed")).toBeTruthy();
  expect(screen.getByText("1 commit")).toBeTruthy();
  unmount();
  const second = repository().commits[0];
  if (!second) throw new Error("expected a commit");
  show(
    report({
      repositories: [
        repository({
          committed: [file("src/a.rs"), file("src/b.rs")],
          commits: [second, { ...second, sha: "d".repeat(40) }],
        }),
      ],
    }),
  );
  expect(screen.getByText("2 files changed")).toBeTruthy();
  expect(screen.getByText("2 commits")).toBeTruthy();
});

test("the pull requests an issue owns head the changes, linked to GitHub, and also show before any run reported", () => {
  const pull = {
    id: "dlv_pr",
    issue_id: "iss_1",
    kind: "pull_request",
    title: "Add retries",
    state: "submitted",
    created_at: "2026-12-01T10:00:00Z",
    updated_at: "2026-12-01T10:00:00Z",
    pull_request: {
      id: "pr_1",
      number: 12,
      state: "merged",
      head_sha: "abcdef1234567",
      url: "https://github.com/acme/app/pull/12",
    },
  } as const;
  const opened = vi.fn();
  const render_ = (value: ChangesReport) =>
    render(
      <I18nProvider i18n={i18n}>
        <QueryClientProvider client={new QueryClient()}>
          <ChangesView
            report={value}
            load={async ({ path }) => stored(path)}
            pullRequests={[pull]}
            onOpenDeliverable={opened}
          />
        </QueryClientProvider>
      </I18nProvider>,
    );
  const first = render_(report());
  const row = document.querySelector('[data-pull-request="12"]');
  expect(row?.textContent).toContain("Pull request #12");
  expect(row?.textContent).toContain("Merged. The change is in the base branch.");
  expect(row?.textContent).toContain("abcdef1");
  expect(row?.querySelector("a")?.getAttribute("href")).toBe("https://github.com/acme/app/pull/12");
  fireEvent.click(screen.getByRole("button", { name: "Waiting for review" }));
  expect(opened).toHaveBeenCalledWith("dlv_pr");
  first.unmount();
  render_(report({ run_id: null, reports: [], repositories: [] }));
  expect(document.querySelector('[data-pull-request="12"]')).toBeTruthy();
  expect(screen.getByText(/No run has finished yet/)).toBeTruthy();
});

const texts = {
  before: "# Plan\n\nShip on Friday after review.\n",
  after: "# Plan\n\nShip on Monday after review.\n",
};

const readable = (
  load: (request: { path: string; runId: string | null }) => Promise<ChangeDocument>,
  files = [file("docs/plan.md", { diff: "not_stored", document: { before: "a", after: "b" } })],
) =>
  render(
    <I18nProvider i18n={i18n}>
      <QueryClientProvider client={new QueryClient()}>
        <ChangesView
          report={report({ repositories: [repository({ committed: files })] })}
          load={async ({ path }) => stored(path)}
          loadDocument={load}
        />
      </QueryClientProvider>
    </I18nProvider>,
  );

test("a changed document offers Read rendered and opens the document view from the two texts", async () => {
  const load = vi.fn(async ({ path }: { path: string }) => ({
    path,
    old_path: null,
    scope: "committed" as const,
    status: "modified" as const,
    ...texts,
  }));
  readable(load);
  fireEvent.click(screen.getByRole("button", { name: "Read rendered" }));
  await waitFor(() => expect(document.querySelector("h1")?.textContent).toBe("Plan"));
  expect(load).toHaveBeenCalledWith(
    expect.objectContaining({ path: "docs/plan.md", scope: "committed", runId: "run_2" }),
  );
  fireEvent.click(screen.getByRole("tab", { name: "What changed" }));
  expect(document.querySelector("del[data-md-removed]")?.textContent).toBe("Friday");
  expect(document.querySelector("ins[data-md-added]")?.textContent).toBe("Monday");
  fireEvent.click(screen.getByRole("button", { name: "Back to the changes" }));
  expect(screen.getByRole("button", { name: "Read rendered" })).toBeTruthy();
});

test("a file that keeps no texts has no Read rendered, and a failed read says so", async () => {
  readable(
    async () => Promise.reject(new Error("no")),
    [file("src/a.rs"), file("docs/plan.md", { document: { before: "a", after: "b" } })],
  );
  expect(screen.getAllByRole("button", { name: "Read rendered" })).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Read rendered" }));
  await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("Could not load"));
});

test("a deleted document says there is no text after the change", async () => {
  readable(async ({ path }) => ({
    path,
    old_path: null,
    scope: "committed",
    status: "deleted",
    before: "# Plan\n",
    after: null,
  }));
  fireEvent.click(screen.getByRole("button", { name: "Read rendered" }));
  await waitFor(() =>
    expect(document.querySelector('[data-document-empty="deleted"]')).toBeTruthy(),
  );
});
