// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { WriteDialog } from "./drive-write";

const refused = (status: number, detail: string) =>
  vi.fn(async (request: Request) =>
    request.method === "POST"
      ? Response.json({ code: "conflict", detail }, { status })
      : Response.json({ items: [] }),
  );

async function showWrite(fetcher: ReturnType<typeof refused>) {
  vi.stubGlobal("fetch", fetcher);
  const session: ApiSession = {
    origin: window.location.origin,
    organizationId: "org_test",
    memberId: "mem_test",
    credential: { kind: "cookie" },
    role: "owner",
  };
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <WriteDialog
            target={{ scope: "organization" }}
            open
            onOpenChange={() => undefined}
            folder="Notes"
            onWritten={() => undefined}
          />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  fireEvent.change(await screen.findByLabelText("Path"), { target: { value: "Notes/plan.md" } });
  fireEvent.change(screen.getByLabelText("Text"), { target: { value: "# Plan" } });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  return screen.findByRole("alert");
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("DRV-1 shows the Drives are full, with the numbers, instead of a path conflict", async () => {
  const alert = await showWrite(
    refused(
      409,
      "drive_full: the organization's Drives hold 184 of 200 MiB of stored content, and this file adds 20 MiB; ask the operator to raise GREMLET_DRIVE_QUOTA_MIB",
    ),
  );
  expect(alert.getAttribute("data-drive-problem")).toBe("full");
  expect(alert.textContent).toContain("The organization’s Drives are full.");
  expect(alert.textContent).toContain("hold 184 of 200 MiB");
  expect(alert.textContent).not.toContain("already at that path");
  expect(alert.textContent).not.toContain("drive_full:");
});

test("a conflict that is not about room still reads as a path or version conflict", async () => {
  const alert = await showWrite(refused(409, "a file is already at that path"));
  expect(alert.getAttribute("data-drive-problem")).toBe("refused");
  expect(alert.textContent).toContain(
    "A file is already at that path. Open it and edit it instead.",
  );
});
