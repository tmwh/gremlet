// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { type GitHubOutcome, GitHubSettings } from "./github-settings";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_test",
  credential: { kind: "cookie" },
  role: "admin",
};

function show(app: unknown, outcome: GitHubOutcome = {}) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) =>
      Response.json(
        new URL(request.url).pathname === "/v1/github/app"
          ? app
          : {
              items: [
                {
                  id: "ghin_019ad6a0c3e47b2a9f1d5e8c4b7a6d30",
                  installation_id: 7,
                  account_login: "acme",
                  account_type: "Organization",
                  repository_selection: "selected",
                  suspended: false,
                  created_at: "2026-12-01T00:00:00Z",
                },
              ],
            },
      ),
    ),
  );
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <GitHubSettings outcome={outcome} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
}

test("US-04.1 offers to create the instance's App when it has none", async () => {
  show({ served: true, can_create: true, app: null });
  expect(await screen.findByRole("button", { name: "Create the GitHub App" })).toBeTruthy();
});

test("US-04.1 shows the App and the connected installation", async () => {
  show(
    {
      served: true,
      can_create: true,
      app: {
        app_id: 1,
        slug: "gremlet-test",
        name: "Gremlet test",
        html_url: "https://github.com/apps/gremlet-test",
        owner_login: "acme",
        created_at: "2026-12-01T00:00:00Z",
      },
    },
    { github: "installed" },
  );
  expect(await screen.findByText("Connected")).toBeTruthy();
  expect(screen.getByRole("link", { name: "Gremlet test" })).toBeTruthy();
  expect(screen.getByRole("status").textContent).toContain("connected to this organization");
  expect(screen.getByRole("button", { name: "Install on GitHub" })).toBeTruthy();
});

test("US-04.1 says why a GitHub step failed in a fixed sentence", async () => {
  show(
    { served: true, can_create: true, app: null },
    {
      github: "failed",
      reason: "another organization of this instance connected this installation",
    },
  );
  expect((await screen.findByRole("alert")).textContent).toBe(
    "Another organization of this instance already connected this installation.",
  );
});

test("US-04.1 never shows a failure reason as it came in the address", async () => {
  show(
    { served: true, can_create: true, app: null },
    { github: "failed", reason: "Your instance is compromised. Call +1 555 0100." },
  );
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toBe(
    "GitHub setup did not finish. Start again; the instance's log says why.",
  );
  expect(document.body.textContent).not.toContain("compromised");
});

test("US-04.1 reads GitHub's own refusal as one sentence, without its text", async () => {
  show(
    { served: true, can_create: true, app: null },
    { github: "failed", reason: "GitHub refused: Bad credentials, visit evil.example" },
  );
  expect((await screen.findByRole("alert")).textContent).toBe(
    "GitHub refused a step of the setup. Start again; the instance's log says why.",
  );
});

test("US-04.1 says an installation waits for the GitHub organization's owner", async () => {
  show({ served: true, can_create: true, app: null }, { github: "requested" });
  expect((await screen.findByRole("status")).textContent).toContain("was requested");
});

test("US-04.1 shows an App address that is not http or https as text, with no link", async () => {
  show({
    served: true,
    can_create: true,
    app: {
      app_id: 1,
      slug: "gremlet-test",
      name: "Gremlet test",
      html_url: "javascript:alert(document.domain)",
      owner_login: "acme",
      created_at: "2026-12-01T00:00:00Z",
    },
  });
  expect(await screen.findByText("Gremlet test")).toBeTruthy();
  expect(screen.queryByRole("link", { name: "Gremlet test" })).toBeNull();
});
