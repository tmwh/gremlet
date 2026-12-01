// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../../api-session";
import { HireDialog } from "./hire-dialog";

function setup(refuse = false) {
  const creates = vi.fn();
  const onCreated = vi.fn();
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) => {
      const path = new URL(request.url).pathname;
      if (path === "/v1/projects") return Response.json({ items: [] });
      if (path === "/v1/templates") return Response.json({ items: [] });
      if (path === "/v1/teams" && request.method === "GET") return Response.json({ items: [] });
      if (path === "/v1/workers") {
        return Response.json({
          items: [
            {
              id: "wkr_mac",
              name: "otter-mac",
              hostname: "otter-mac",
              harnesses: [{ harness: "codex" }],
            },
          ],
        });
      }
      if (path === "/v1/workers/logins") {
        return Response.json({
          items: [
            {
              id: "acc_a",
              worker_id: "wkr_mac",
              harness: "oh_my_pi",
              provider: "anthropic",
              chosen: false,
            },
            {
              id: "acc_b",
              worker_id: "wkr_mac",
              harness: "oh_my_pi",
              provider: "openai-codex",
              chosen: true,
            },
          ],
        });
      }
      if (path === "/v1/teams" && request.method === "POST") {
        creates(await request.json());
        return refuse
          ? Response.json(
              {
                title: "Invalid input",
                status: 400,
                code: "invalid_input",
                detail: "the model is not known",
              },
              { status: 400 },
            )
          : Response.json({ id: "team_new", name: "Builders", agents: [] }, { status: 201 });
      }
      throw new Error(`Unexpected request to ${path}`);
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
          <HireDialog projectId="prj_shop" onCreated={onCreated} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Hire a team" }));
  expect(screen.getByRole("radio", { name: /^Blank team/ })).toHaveProperty("checked", true);
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  return { creates, onCreated };
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("creates a team with write access and the lead's model and effort, on the harness the worker has", async () => {
  const { creates, onCreated } = setup();
  await waitFor(() => expect(screen.getByLabelText("Harness")).toHaveProperty("value", "codex"));
  expect(screen.getByLabelText("Repository access")).toHaveProperty("value", "write");
  fireEvent.change(screen.getByLabelText("Team name"), { target: { value: " Builders " } });
  fireEvent.change(screen.getByLabelText("Lead's model"), { target: { value: "gpt-6-luna" } });
  fireEvent.change(screen.getByLabelText("Effort"), { target: { value: "low" } });
  fireEvent.click(screen.getByRole("button", { name: "Hire Builders" }));
  await waitFor(() => expect(onCreated).toHaveBeenCalled());
  expect(creates).toHaveBeenCalledWith({
    project_id: "prj_shop",
    name: "Builders",
    purpose: null,
    harness: "codex",
    repo_access: "write",
    lead: { name: "Lead", model: "gpt-6-luna", effort: "low" },
  });
});

test("names the oh-my-pi login the worker uses, and shows the platform's refusal", async () => {
  const { creates } = setup(true);
  fireEvent.change(screen.getByLabelText("Harness"), { target: { value: "oh_my_pi" } });
  expect(screen.getByLabelText("Lead's model")).toHaveProperty(
    "placeholder",
    "For example openai-codex/gpt-6-luna",
  );
  expect(await screen.findByText("openai-codex")).toBeTruthy();
  expect(screen.queryByText("anthropic")).toBeNull();
  fireEvent.change(screen.getByLabelText("Team name"), { target: { value: "Pi" } });
  fireEvent.click(screen.getByRole("button", { name: "Hire Pi" }));
  expect(await screen.findByRole("alert")).toHaveProperty("textContent", "The model is not known.");
  expect(creates.mock.calls[0]?.[0]).toMatchObject({ harness: "oh_my_pi", lead: { model: null } });
});
