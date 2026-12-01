// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../../api-session";
import type { WorkerRepository } from "./queries";
import { WorkerRepositories } from "./worker-repositories";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("US-08.3 groups reported repository copies by worker and shows reported fetch data", async () => {
  const projectId = "prj_atlas";
  const fetchedAt = "2026-11-20T12:15:00Z";
  const firstCopy: WorkerRepository = {
    worker_id: "wrk_atlas",
    repository_id: "rep_atlas",
    remote_url: "https://git.example.test/acme/atlas.git?download=1",
    fetch: "blobless",
    size_bytes: 2_500_000_000,
    clone_millis: 90_000,
    last_fetch_at: fetchedAt,
    updated_at: fetchedAt,
    warm_checkout: false,
  };
  const items: WorkerRepository[] = [
    firstCopy,
    { ...firstCopy, worker_id: "wrk_other", fetch: "full", last_fetch_at: null, clone_millis: 0 },
    {
      ...firstCopy,
      repository_id: "rep_docs",
      remote_url: "git@git.example.test:acme/docs.git",
      fetch: "shallow",
      size_bytes: 3_000_000,
    },
  ];
  vi.stubGlobal("fetch", async (request: Request) => {
    expect(new URL(request.url).pathname).toBe(`/v1/projects/${projectId}/worker-repositories`);
    return Response.json({ items });
  });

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
          <WorkerRepositories
            projectId={projectId}
            workers={new Map([["wrk_atlas", "Atlas host"]])}
          />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );

  const knownWorker = await screen.findByRole("heading", { name: "Atlas host" });
  const known = within(knownWorker.parentElement as HTMLElement);
  expect(known.getAllByRole("heading", { level: 5 }).map((h) => h.textContent)).toEqual([
    "git.example.test/acme/atlas.git",
    "git.example.test/acme/docs.git",
  ]);
  expect(known.getByText("History without old file contents")).toBeTruthy();
  expect(known.getByText("Recent history only")).toBeTruthy();
  expect(known.getByText("2.5 GB")).toBeTruthy();
  expect(known.getByText("3 MB")).toBeTruthy();
  expect(known.getAllByText("1 min 30 sec")).toHaveLength(2);
  const fetchDate = new Intl.DateTimeFormat("en", { dateStyle: "medium", timeStyle: "short" });
  expect(
    known.getAllByText(fetchDate.format(new Date(fetchedAt)))[0]?.getAttribute("dateTime"),
  ).toBe(fetchedAt);

  const unknownWorker = screen.getByRole("heading", { name: "wrk_other" });
  const unknown = within(unknownWorker.parentElement as HTMLElement);
  expect(unknown.getByText("Everything")).toBeTruthy();
  expect(unknown.getAllByText("Not reported")).toHaveLength(2);
});
