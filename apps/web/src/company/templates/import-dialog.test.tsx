// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../../api-session";
import { ImportDialog, readTemplateFile } from "./import-dialog";

const file = {
  format: 1,
  root: { template: "release-crew", version: 2 },
  templates: [
    {
      slug: "release-crew",
      name: "Release crew",
      versions: [
        { version: 2, node: { name: "Release", harness: "codex", lead: { name: "Lead" } } },
      ],
    },
    {
      slug: "docs-desk",
      name: "Docs desk",
      versions: [
        { version: 1, node: { name: "Docs", harness: "claude_code", lead: { name: "Lead" } } },
      ],
    },
  ],
};

function setup(conflict = false) {
  const previews = vi.fn();
  const imports = vi.fn();
  const onOpen = vi.fn();
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) => {
      const path = new URL(request.url).pathname;
      if (path === "/v1/template-imports/preview") {
        previews(await request.json());
        return Response.json({
          hash: "hash-1",
          root: file.root,
          versions: [
            { template: "release-crew", version: 2, action: "add" },
            { template: "docs-desk", version: 1, action: "skip" },
          ],
          conflicts: conflict
            ? [{ template: "release-crew", version: 2, reason: "version 2 here differs" }]
            : [],
          tree: [
            {
              path: "Release",
              template: "release-crew",
              version: 2,
              name: "Release",
              harness: "codex",
              repo_access: "write",
              grants: [],
              agents: [{ kind: "lead", name: "Lead", model: "gpt-6-luna" }],
              rules: [],
            },
            {
              path: "Release/docs",
              parent_path: "Release",
              template: "docs-desk",
              version: 1,
              min_standing: 0,
              max_total: 2,
              name: "Docs",
              harness: "claude_code",
              grants: [],
              agents: [{ kind: "lead", name: "Lead" }],
              rules: [],
            },
          ],
          defaults: [],
        });
      }
      if (path === "/v1/template-imports") {
        imports(await request.json());
        return Response.json({
          templates: [{ slug: "release-crew", name: "Release crew", current_version: 2 }],
        });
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
          <ImportDialog open onOpenChange={() => {}} onOpen={onOpen} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return { previews, imports, onOpen };
}

function choose(text: string) {
  fireEvent.change(screen.getByLabelText("Template file"), {
    target: { files: [new File([text], "release-crew.json", { type: "application/json" })] },
  });
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("reads only template files it understands", () => {
  expect(readTemplateFile("not json")).toBe("unreadable");
  expect(readTemplateFile(JSON.stringify({ name: "x" }))).toBe("unreadable");
  expect(readTemplateFile(JSON.stringify({ ...file, format: 2 }))).toBe("newer");
  expect(readTemplateFile(JSON.stringify({ ...file, templates: [] }))).toBe("damaged");
  expect(readTemplateFile(JSON.stringify(file))).toEqual(file);
});

test("previews what a file adds and keeps, then imports it against that preview", async () => {
  const { previews, imports, onOpen } = setup();
  choose(JSON.stringify(file));
  expect(await screen.findByText("Release crew version 2, new here")).toBeTruthy();
  expect(screen.getByText("Docs desk version 1, already here and unchanged")).toBeTruthy();
  expect(screen.getByText(/0 at the start · up to 2/)).toBeTruthy();
  expect(previews).toHaveBeenCalledWith({ file });

  fireEvent.click(screen.getByRole("button", { name: "Add 1 template" }));
  expect(await screen.findByText(/Added Release crew version 2\./)).toBeTruthy();
  expect(imports).toHaveBeenCalledWith({ file, preview_hash: "hash-1" });
  fireEvent.click(screen.getByRole("button", { name: "Open Release crew" }));
  expect(onOpen).toHaveBeenCalledWith("release-crew");
});

test("says why a file cannot be imported and adds nothing", async () => {
  const { imports } = setup(true);
  choose(JSON.stringify(file));
  expect(await screen.findByText("This file cannot be imported")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Add 1 template" })).toHaveProperty("disabled", true);

  choose(JSON.stringify({ ...file, format: 9 }));
  await waitFor(() =>
    expect(screen.getByRole("alert").textContent).toBe(
      "This file was made by a newer Gremlet. Nothing was added.",
    ),
  );
  expect(imports).not.toHaveBeenCalled();
});
