// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../../api-session";
import type { Team } from "../queries";
import { ArchiveTeamDialog } from "./team-line-dialogs";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("says why the platform refused to archive a team with a live run, and keeps the dialog open", async () => {
  const onOpenChange = vi.fn();
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) => {
      const path = new URL(request.url).pathname;
      if (path === "/v1/teams/team_core/archive") {
        return Response.json(
          {
            title: "Conflict",
            status: 409,
            code: "conflict",
            detail: "the team has a run that has not ended; stop it or let it end first",
          },
          { status: 409 },
        );
      }
      return Response.json({ items: [] });
    }),
  );
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider
          value={{
            origin: window.location.origin,
            organizationId: "org_test",
            memberId: "mem_test",
            credential: { kind: "cookie" },
            role: "owner",
          }}
        >
          <ArchiveTeamDialog
            team={{ id: "team_core", name: "Core", project_id: "prj_atlas" } as Team}
            open
            onOpenChange={onOpenChange}
          />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Archive Core" }));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "The team has a run that has not ended; stop it or let it end first.",
  );
  expect(onOpenChange).not.toHaveBeenCalled();
});
