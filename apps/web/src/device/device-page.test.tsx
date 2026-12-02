// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { messages } from "../locales/en/messages.po";
import { DeviceAnswer } from "./device-page";

vi.mock("../theme-menu", () => ({ ThemeMenu: () => null }));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const organizations = [
  { id: "org_one", name: "Gremlet HQ", role: "owner" },
  { id: "org_two", name: "Side Yard", role: "member" },
];

const lookup = (organization: (typeof organizations)[number], elevated = false) => ({
  client: { id: "gremlet-cli", name: "Gremlet CLI", kind: "builtin", host: null },
  expires_at: new Date(Date.now() + 600_000).toISOString(),
  organization,
  requested_at: new Date(Date.now() - 120_000).toISOString(),
  requested_from: "203.0.113.24",
  scopes: [
    {
      name: "read",
      description: "Every read.",
      requested: true,
      allowed_by_role: true,
      elevated: false,
    },
    {
      name: "workers",
      description: "Changes where teams run.",
      requested: true,
      allowed_by_role: true,
      elevated,
    },
  ],
});

const problem = (status: number) =>
  new Response(JSON.stringify({ code: "x", status, title: "x", type: "about:blank" }), {
    status,
    headers: { "content-type": "application/problem+json" },
  });
const json = (body: unknown) =>
  new Response(JSON.stringify(body), { headers: { "content-type": "application/json" } });

function mount(
  handler: (path: string, organization: string | null) => Response,
  code = "ABCD-EFGH",
) {
  const calls: string[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) => {
      const path = new URL(request.url).pathname;
      calls.push(path + " " + request.headers.get("Gremlet-Organization"));
      return handler(path, request.headers.get("Gremlet-Organization"));
    }),
  );
  const i18n = setupI18n({ locale: "en", messages: { en: messages } });
  i18n.activate("en");
  render(
    <I18nProvider i18n={i18n}>
      <DeviceAnswer origin={window.location.origin} organizations={organizations} linked={code} />
    </I18nProvider>,
  );
  return calls;
}

test("a read that fails says nothing was signed in and tries again on request", async () => {
  let reads = 0;
  mount((path) => {
    if (path !== "/v1/device-requests/lookup") throw new Error(path);
    reads += 1;
    return reads === 1 ? problem(500) : json(lookup(organizations[0] as never));
  });
  expect(
    await screen.findByText(/Could not check the code\. Nothing was signed in\./),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(await screen.findByText(/Approve only a sign-in you started/)).toBeTruthy();
  expect(reads).toBe(2);
});

test("an approval refused for another organization reads the code again and starts the ticks over", async () => {
  let reads = 0;
  const calls = mount((path) => {
    if (path === "/v1/device-requests/lookup") {
      reads += 1;
      return json(lookup(organizations[0] as never, true));
    }
    if (path === "/v1/device-requests/approve") return problem(409);
    throw new Error(path);
  });
  const workers = (await screen.findByRole("checkbox", { name: /workers/ })) as HTMLInputElement;
  fireEvent.click(workers);
  expect(workers.checked).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Approve" }));
  expect(await screen.findByText(/shown for another organization/)).toBeTruthy();
  const again = (await screen.findByRole("checkbox", { name: /workers/ })) as HTMLInputElement;
  expect(again.checked).toBe(false);
  expect(reads).toBe(2);
  expect(calls.filter((call) => call.startsWith("/v1/device-requests/approve"))).toHaveLength(1);
});

test("a read in another organization that fails puts the choice back", async () => {
  mount((path, organization) => {
    if (path !== "/v1/device-requests/lookup") throw new Error(path);
    return organization === "org_two" ? problem(500) : json(lookup(organizations[0] as never));
  });
  const second = await screen.findByRole("radio", { name: /Side Yard/ });
  fireEvent.click(second);
  await waitFor(() =>
    expect(
      screen.getByText(/Could not check the code in Side Yard, so this is still for Gremlet HQ/),
    ).toBeTruthy(),
  );
  expect((screen.getByRole("radio", { name: /Gremlet HQ/ }) as HTMLInputElement).checked).toBe(
    true,
  );
});
