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

vi.mock("./add-worker-dialog", () => ({ AddWorkerDialog: () => null }));

const timestamp = "2026-12-01T05:00:00Z";
const worker: Worker = {
  id: "wkr_laptop",
  name: "otter-mac",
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
  container_runtime: false,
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

const accountDefaults: Record<string, unknown> = {
  "/v1/workers/logins": { items: [] },
  "/v1/organization/keys": { items: [] },
  "/v1/organization": { unofficial_client_logins: "allowed" },
};

async function openPage(
  path: string,
  get: (url: URL, request: Request) => Response | Promise<Response>,
  role: "owner" | "admin" | "member" = "member",
) {
  vi.stubGlobal("scrollTo", vi.fn());
  const fetch = vi.fn(async (request: Request) => {
    expect(request.headers.get("Gremlet-Organization")).toBe("org_test");
    const url = new URL(request.url);
    try {
      return await get(url, request);
    } catch (error) {
      if (url.pathname in accountDefaults) return Response.json(accountDefaults[url.pathname]);
      throw error;
    }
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
            role,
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
                  name: "Build box",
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
  expect(within(server).getByText("Shared worker · runs nothing without containers")).toBeTruthy();
  expect(within(server).getByText("Build box")).toBeTruthy();
  expect(server.textContent).toContain("build-host · ");
  expect(laptop.textContent).not.toContain("otter-mac · ");
  expect(workerRequests).toEqual([null, "second"]);

  fireEvent.click(within(laptop).getByRole("link", { name: /otter-mac/ }));
  expect(await screen.findByRole("heading", { name: worker.name })).toBeTruthy();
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

test("US-07 shows each harness's login on a personal worker and lets its owner stop using one", async () => {
  const login = {
    id: "acc_claude",
    worker_id: worker.id,
    harness: "claude_code",
    provider: "anthropic",
    state: "signed_in",
    acknowledged: true,
    official_client: true,
    blocked: null,
    acknowledged_version: 1,
    notice: { kind: "terms", version: 1, text: "Terms." },
    limits: [],
    created_at: timestamp,
  };
  let signedOut: unknown;
  await openPage(
    `/workers/${worker.id}`,
    async ({ pathname }, request) => {
      switch (pathname) {
        case "/v1/workers":
          return Response.json({
            items: [
              {
                ...worker,
                harnesses: [
                  { harness: "claude_code", versions: ["2.1.0"] },
                  { harness: "codex", versions: ["0.9.0"] },
                  { harness: "oh_my_pi", versions: [] },
                ],
              },
            ],
          });
        case "/v1/projects":
          return Response.json({ items: [] });
        case "/v1/workers/logins":
          expect(new URL(request.url).searchParams.get("worker_id")).toBe(worker.id);
          return Response.json({ items: signedOut ? [] : [login] });
        case "/v1/organization/keys":
          return Response.json({
            items: [
              { id: "okey_codex", harness: "codex", provider: "openai", created_at: timestamp },
            ],
          });
        case "/v1/workers/logins/sign-out":
          signedOut = await request.json();
          return Response.json({
            login,
            left_on_worker:
              "Gremlet stops using this login; it stays on the machine and usable outside Gremlet.",
          });
        default:
          throw new Error(`Unexpected request: ${pathname}`);
      }
    },
    "owner",
  );

  const harnesses = await screen.findByRole("list", { name: "Harnesses" });
  const claude = within(harnesses).getByRole("listitem", { name: "Claude Code" });
  expect(within(claude).getByText("Signed in · anthropic")).toBeTruthy();
  expect(within(claude).getByText("2.1.0")).toBeTruthy();
  expect(
    within(harnesses).getByText("Not signed in · runs use the organization's openai API key"),
  ).toBeTruthy();
  const omp = within(harnesses).getByRole("listitem", { name: "oh-my-pi" });
  expect(within(omp).getByText("Not signed in · nothing can run")).toBeTruthy();
  expect(within(omp).getByRole("button", { name: "Sign in" })).toBeTruthy();

  fireEvent.click(within(claude).getByRole("button", { name: "Stop using" }));
  const dialog = await screen.findByRole("dialog", { name: "Stop using this login" });
  expect(dialog.textContent).toContain("It stays signed in on that computer outside Gremlet.");
  fireEvent.click(within(dialog).getByRole("button", { name: "Stop using" }));
  expect(
    await screen.findByText(
      "Gremlet stops using this login; it stays on the machine and usable outside Gremlet.",
    ),
  ).toBeTruthy();
  expect(signedOut).toEqual({
    worker_id: worker.id,
    harness: "claude_code",
    provider: "anthropic",
  });
  expect(await within(claude).findByText("Not signed in · nothing can run")).toBeTruthy();
});

test("only owners and admins manage a shared worker's logins", async () => {
  await openPage(`/workers/${worker.id}`, ({ pathname }) => {
    switch (pathname) {
      case "/v1/workers":
        return Response.json({
          items: [
            { ...worker, owner_member_id: null, harnesses: [{ harness: "codex", versions: [] }] },
          ],
        });
      case "/v1/projects":
        return Response.json({ items: [] });
      default:
        throw new Error(`Unexpected request: ${pathname}`);
    }
  });
  const harnesses = await screen.findByRole("list", { name: "Harnesses" });
  expect(within(harnesses).queryByRole("button")).toBeNull();
  expect(screen.getByText("Owners and admins manage this worker's logins.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Remove worker" })).toBeNull();
});

test("a login already on the computer shows as signed in and is put to use after its notice", async () => {
  const present = {
    id: "acc_codex",
    worker_id: worker.id,
    harness: "codex",
    provider: "openai",
    state: "signed_in",
    acknowledged: false,
    official_client: true,
    blocked: "needs_acknowledgement",
    notice: { kind: "terms", version: 2, text: "OpenAI terms." },
    limits: [],
    created_at: null,
  };
  let acknowledged: unknown;
  await openPage(`/workers/${worker.id}`, async ({ pathname }, request) => {
    switch (pathname) {
      case "/v1/workers":
        return Response.json({
          items: [{ ...worker, harnesses: [{ harness: "codex", versions: ["0.9.0"] }] }],
        });
      case "/v1/projects":
        return Response.json({ items: [] });
      case "/v1/workers/logins":
        return Response.json({
          items: [acknowledged ? { ...present, acknowledged: true, blocked: null } : present],
        });
      case "/v1/workers/logins/acknowledge":
        acknowledged = await request.json();
        return Response.json({ ...present, acknowledged: true, blocked: null });
      default:
        throw new Error(`Unexpected request: ${pathname}`);
    }
  });

  const codex = await screen.findByRole("listitem", { name: "Codex CLI" });
  expect(
    within(codex).getByText("Signed in on this computer · not used by Gremlet yet"),
  ).toBeTruthy();
  expect(within(codex).queryByRole("button", { name: "Sign in" })).toBeNull();
  expect(within(codex).queryByRole("button", { name: "Stop using" })).toBeNull();
  fireEvent.click(within(codex).getByRole("button", { name: "Use this login" }));
  const dialog = await screen.findByRole("dialog", { name: "Provider terms" });
  expect(dialog.textContent).toContain("OpenAI terms.");
  const use = within(dialog).getByRole("button", { name: "Use this login" });
  expect((use as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(
    within(dialog).getByRole("checkbox", { name: "I have read the provider's terms." }),
  );
  fireEvent.click(use);
  expect(await within(codex).findByText("Signed in · openai")).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(acknowledged).toEqual({
    worker_id: worker.id,
    harness: "codex",
    provider: "openai",
    notice_version: 2,
  });
});
