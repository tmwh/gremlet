// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
  useParams,
} from "@tanstack/react-router";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../api-session";
import type { Project } from "../company/queries";
import type { Worker, WorkerRepository } from "../company/workspace/queries";
import { WORKER_ENROLLMENT_LABEL } from "./worker-labels";
import { WorkerPage } from "./worker-page";
import { WorkersPage } from "./workers-page";

vi.mock("./worker-accounts", () => ({ WorkerAccounts: () => null }));
vi.mock("./add-worker-dialog", () => ({ AddWorkerDialog: () => null }));

const timestamp = "2026-12-01T05:00:00Z";
const worker: Worker = {
  id: "wkr_laptop",
  hostname: "otter-mac",
  owner_member_id: "mem_test",
  os: "macos",
  arch: "aarch64",
  status: "online",
  availability: "draining",
  created_at: timestamp,
  last_seen_at: timestamp,
  worker_version: "0.2.0",
  key_fingerprint: "SHA256:fixture",
  labels: { region: "west", [WORKER_ENROLLMENT_LABEL]: "internal-correlation" },
  workspace_modes: ["worktree", "existing"],
  harnesses: [],
};
const repository: WorkerRepository = {
  worker_id: worker.id,
  repository_id: "rep_delivery",
  remote_url: "https://fixture:example@git.example.test/delivery/app.git?ignored=value#ignored",
  size_bytes: 250_000_000,
  clone_millis: 800,
  fetch: "blobless",
  last_fetch_at: timestamp,
  updated_at: timestamp,
  warm_checkout: false,
};
const project: Project = {
  id: "prj_delivery",
  name: "Delivery",
  key: "DLV",
  instructions: "",
  settings: {},
  visibility: "organization",
  created_at: timestamp,
  updated_at: timestamp,
  repositories: [
    {
      id: repository.repository_id,
      project_id: "prj_delivery",
      remote_url: repository.remote_url,
      provider: "git",
      default_branch: "main",
      created_at: timestamp,
    },
  ],
};

async function openPage(path: string, get: (url: URL) => Response) {
  vi.stubGlobal("scrollTo", vi.fn());
  const fetch = vi.fn(async (request: Request) => {
    expect(request.headers.get("Gremlet-Organization")).toBe("org_test");
    return get(new URL(request.url));
  });
  vi.stubGlobal("fetch", fetch);
  const root = createRootRoute();
  const workers = createRoute({
    getParentRoute: () => root,
    path: "/workers",
    component: WorkersPage,
  });
  const workerDetail = createRoute({
    getParentRoute: () => root,
    path: "/workers/$workerId",
    component: () => <WorkerPage workerId={useParams({ strict: false }).workerId ?? ""} />,
  });
  const projectDetail = createRoute({ getParentRoute: () => root, path: "/projects/$projectId" });
  const router = createRouter({
    routeTree: root.addChildren([workers, workerDetail, projectDetail]),
    history: createMemoryHistory({ initialEntries: [path] }),
  });
  await router.load();
  const queryClient = new QueryClient();
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={queryClient}>
        <ApiSessionContext.Provider
          value={{
            origin: window.location.origin,
            organizationId: "org_test",
            memberId: "mem_test",
            credential: { kind: "cookie" },
          }}
        >
          <RouterProvider router={router} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return fetch;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("US-05.2 shows reported worker state and machine details, with a link to Project Workspace", async () => {
  const workerRequests: (string | null)[] = [];
  const fetch = await openPage("/workers", ({ pathname, searchParams }) => {
    switch (pathname) {
      case "/v1/workers": {
        const cursor = searchParams.get("cursor");
        workerRequests.push(cursor);
        return cursor
          ? Response.json({
              items: [
                {
                  ...worker,
                  id: "wkr_server",
                  hostname: "build-host",
                  owner_member_id: null,
                  status: "offline",
                  pool: "build",
                },
              ],
            })
          : Response.json({ items: [worker], next_cursor: "second" });
      }
      case "/v1/projects":
        return Response.json({
          items: [project, { ...project, id: "prj_empty", repositories: [] }],
        });
      case "/v1/projects/prj_delivery/worker-repositories":
        expect(searchParams.get("worker_id")).toBe(worker.id);
        return Response.json({
          items: [
            repository,
            {
              ...repository,
              worker_id: "wkr_server",
              repository_id: "rep_other",
              remote_url: "ssh://git.example.test/other.git",
            },
          ],
        });
      default:
        throw new Error(`Unexpected request: ${pathname}`);
    }
  });

  const table = await screen.findByRole("table", { name: "Workers" });
  const laptop = within(table).getByRole("row", { name: /otter-mac/ });
  const server = within(table).getByRole("row", { name: /build-host/ });
  expect(within(laptop).getByText("Online")).toBeTruthy();
  expect(within(laptop).getByText("Draining")).toBeTruthy();
  expect(within(laptop).getByText("Your personal worker")).toBeTruthy();
  expect(within(server).getByText("Offline")).toBeTruthy();
  expect(within(server).queryByText("Draining")).toBeNull();
  expect(within(server).getByText("Organization worker")).toBeTruthy();
  expect(workerRequests).toEqual([null, "second"]);

  fireEvent.click(within(laptop).getByRole("link", { name: /otter-mac/ }));
  expect(await screen.findByRole("heading", { name: worker.hostname })).toBeTruthy();
  expect(screen.getByText("macos · aarch64")).toBeTruthy();
  expect(screen.getByText("0.2.0")).toBeTruthy();
  expect(screen.getByText("region: west")).toBeTruthy();
  expect(screen.queryByText(/internal-correlation/)).toBeNull();
  const workspace = await screen.findByRole("link", { name: "Open Workspace for Delivery" });
  expect(workspace.getAttribute("href")).toBe("/projects/prj_delivery?tab=workspace");
  expect(screen.getByText("git.example.test/delivery/app.git")).toBeTruthy();
  expect(screen.getByText("250 MB")).toBeTruthy();
  expect(screen.queryByText(/fixture:example|ignored=value|other\.git/)).toBeNull();
  expect(fetch.mock.calls.some(([request]) => request.url.includes("prj_empty"))).toBe(false);
});

test("a failed repository request is retryable and isn’t shown as no reports", async () => {
  let repositoryRequests = 0;
  await openPage(`/workers/${worker.id}`, ({ pathname }) => {
    switch (pathname) {
      case "/v1/workers":
        return Response.json({ items: [worker] });
      case "/v1/projects":
        return Response.json({ items: [project] });
      case "/v1/projects/prj_delivery/worker-repositories":
        repositoryRequests++;
        return repositoryRequests === 1
          ? new Response(null, { status: 500 })
          : Response.json({ items: [] });
      default:
        throw new Error(`Unexpected request: ${pathname}`);
    }
  });

  const empty = "This worker hasn’t reported a repository copy for any project you can view.";
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Could not load all repository reports",
  );
  expect(screen.queryByText(empty)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(await screen.findByText(empty)).toBeTruthy();
});
