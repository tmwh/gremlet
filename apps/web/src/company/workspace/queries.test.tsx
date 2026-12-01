// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../../api-session";
import {
  useCanEditWorkspacePolicy,
  useClearWorkspacePolicy,
  useResolvedWorkspacePolicy,
  useSetWorkspacePolicy,
} from "./queries";

const projectId = "prj_00000000000000000000000000000001";
const teamId = "team_00000000000000000000000000000001";
const workerId = "wrk_00000000000000000000000000000001";

function setup(role: ApiSession["role"], fetcher: typeof fetch) {
  vi.stubGlobal("fetch", fetcher);
  const session: ApiSession = {
    origin: window.location.origin,
    memberId: "mem_00000000000000000000000000000001",
    organizationId: "org_00000000000000000000000000000001",
    credential: { kind: "cookie" },
    role,
  };
  const cache = new QueryClient();
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={cache}>
      <ApiSessionContext.Provider value={session}>{children}</ApiSessionContext.Provider>
    </QueryClientProvider>
  );
  return { cache, session, wrapper };
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("members can resolve policy but cannot submit or clear an override", async () => {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValue(Response.json({ mode: { value: "worktree", source: "project" } }));
  const { wrapper } = setup("member", fetcher);
  const { result } = renderHook(
    () => ({
      canEdit: useCanEditWorkspacePolicy(),
      read: useResolvedWorkspacePolicy(projectId, { team_id: teamId, worker_id: workerId }),
      set: useSetWorkspacePolicy(projectId, { team_id: teamId }),
      clear: useClearWorkspacePolicy(projectId, { worker_id: workerId }),
    }),
    { wrapper },
  );

  expect(result.current.canEdit).toBe(false);
  await waitFor(() => expect(result.current.read.data?.mode.source).toBe("project"));
  const [request] = fetcher.mock.calls[0] ?? [];
  if (!(request instanceof Request)) throw new Error("Expected a policy request");
  const url = new URL(request.url);
  expect(url.pathname).toBe(`/v1/projects/${projectId}/workspace-policy/resolved`);
  expect(Object.fromEntries(url.searchParams)).toEqual({ team_id: teamId, worker_id: workerId });
  await expect(result.current.set.mutateAsync({ max_workspaces: 2 })).rejects.toThrow("read-only");
  await expect(result.current.clear.mutateAsync()).rejects.toThrow("read-only");
  expect(fetcher).toHaveBeenCalledOnce();
});

test.each(["owner", "admin"] as const)(
  "%s writes the local scope and invalidates its resolutions",
  async (role) => {
    const requests: { url: URL; body: unknown; client: string | null }[] = [];
    const { wrapper, cache, session } = setup(role, async (request, init) => {
      if (!(request instanceof Request)) throw new Error("Expected a policy request");
      requests.push({
        url: new URL(request.url),
        body: await request.json(),
        client: new Headers(init?.headers).get("Gremlet-Client"),
      });
      return Response.json({ settings: {} });
    });
    const key = [
      "company",
      session.origin,
      session.organizationId,
      session.memberId,
      "workspace-policy",
    ];
    const policyKey = [...key, projectId, "resolved", { worker_id: workerId }];
    const otherPolicyKey = [...key, "prj_other"];
    cache.setQueryData(policyKey, {});
    cache.setQueryData(otherPolicyKey, {});
    const { result } = renderHook(
      () => ({
        canEdit: useCanEditWorkspacePolicy(),
        set: useSetWorkspacePolicy(projectId, { worker_id: workerId }),
        clear: useClearWorkspacePolicy(projectId, { worker_id: workerId }),
      }),
      { wrapper },
    );
    expect(result.current.canEdit).toBe(true);
    await result.current.set.mutateAsync({ max_workspaces: 2, sparse_paths: ["apps/web"] });
    await result.current.clear.mutateAsync();
    expect(
      requests.map(({ url, body, client }) => ({
        origin: url.origin,
        path: url.pathname,
        body,
        client,
      })),
    ).toEqual([
      {
        origin: session.origin,
        path: `/v1/projects/${projectId}/workspace-policy`,
        body: { worker_id: workerId, max_workspaces: 2, sparse_paths: ["apps/web"] },
        client: "web",
      },
      {
        origin: session.origin,
        path: `/v1/projects/${projectId}/workspace-policy/clear`,
        body: { worker_id: workerId },
        client: "web",
      },
    ]);
    expect(cache.getQueryState(policyKey)?.isInvalidated).toBe(true);
    expect(cache.getQueryState(otherPolicyKey)?.isInvalidated).toBe(false);
  },
);
