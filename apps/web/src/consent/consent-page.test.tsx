// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { messages } from "../locales/en/messages.po";
import { ConsentAnswer, ConsentPage, ConsentRefused } from "./consent-page";

vi.mock("../theme-menu", () => ({ ThemeMenu: () => null, ThemeMenuList: () => null }));
vi.mock("../instance-config", () => ({
  getInstanceUrl: () => new URL("https://gremlet.example"),
}));
vi.mock("../web-auth", () => ({
  useWebAuth: () => ({ state: { kind: "signed-out" }, signIn: vi.fn(), retry: vi.fn() }),
}));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const organizations = [
  { id: "org_one", name: "Gremlet HQ", role: "owner" },
  { id: "org_two", name: "Side Yard", role: "member" },
];

const lookup = (
  organization: (typeof organizations)[number],
  kind: "registered" | "metadata_document" = "registered",
) => ({
  client: { id: "c", name: "Gremlet Desktop", kind, host: "quill.example.com" },
  expires_at: new Date(Date.now() + 600_000).toISOString(),
  id: "oar_1",
  organization,
  redirect_uri: "https://gremlet-desktop.example.net/callback",
  requested_at: new Date().toISOString(),
  requested_from: "203.0.113.24",
  resource: "https://gremlet.example/mcp",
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
      elevated: true,
    },
    {
      name: "usage.read",
      description: "Usage.",
      requested: true,
      allowed_by_role: true,
      elevated: false,
    },
    {
      name: "staffing",
      description: "Hires.",
      requested: false,
      allowed_by_role: true,
      elevated: true,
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
  handler: (path: string, organization: string | null, body: unknown) => Response,
  go = vi.fn(),
) {
  const calls: { path: string; body: unknown }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) => {
      const path = new URL(request.url).pathname;
      const text = await request.clone().text();
      const body = text ? JSON.parse(text) : undefined;
      calls.push({ path, body });
      return handler(path, request.headers.get("Gremlet-Organization"), body);
    }),
  );
  const i18n = setupI18n({ locale: "en", messages: { en: messages } });
  i18n.activate("en");
  render(
    <I18nProvider i18n={i18n}>
      <ConsentAnswer
        origin={window.location.origin}
        organizations={organizations}
        request="oar_1"
        go={go}
      />
    </I18nProvider>,
  );
  return { calls, go };
}

test("the return host leads, a self-registered app is not verified, and only ticked scopes are granted", async () => {
  const { calls, go } = mount((path) =>
    path === "/v1/oauth-requests/oar_1"
      ? json(lookup(organizations[0] as never))
      : json({
          redirect_to: "https://gremlet-desktop.example.net/callback?code=x",
          scopes: ["read"],
        }),
  );
  expect((await screen.findByText(/Not verified\./)).textContent).toContain("Not verified.");
  expect(document.querySelector("[data-return-host]")?.textContent).toBe(
    "gremlet-desktop.example.net",
  );
  expect((document.querySelector('[data-scope="workers"]') as HTMLInputElement).checked).toBe(
    false,
  );
  expect((document.querySelector('[data-scope="read"]') as HTMLInputElement).checked).toBe(true);
  expect((document.querySelector('[data-scope="usage.read"]') as HTMLInputElement).checked).toBe(
    false,
  );
  expect(document.querySelector('[data-scope="staffing"]')).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Allow" }));
  await waitFor(() =>
    expect(go).toHaveBeenCalledWith("https://gremlet-desktop.example.net/callback?code=x"),
  );
  const approve = calls.find((call) => call.path === "/v1/oauth-requests/approve");
  expect(approve?.body).toEqual({ id: "oar_1", organization_id: "org_one", scopes: ["read"] });
});

test("an answer that sends the member anywhere but the address shown is not followed", async () => {
  const { go } = mount((path) =>
    path === "/v1/oauth-requests/oar_1"
      ? json(lookup(organizations[0] as never))
      : json({
          redirect_to: "https://gremlet-desktop.example.net.evil.org/callback?code=x",
          scopes: ["read"],
        }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Allow" }));
  expect(await screen.findByText(/This request is no longer valid/)).toBeTruthy();
  expect(go).not.toHaveBeenCalled();
});

test("a published app that returns to another host says so", async () => {
  mount(() => json(lookup(organizations[0] as never, "metadata_document")));
  expect(await screen.findByText(/Published at quill\.example\.com/)).toBeTruthy();
  expect(
    screen.getByText(/It sends you to another host than the one it is published at/),
  ).toBeTruthy();
});

test("a request that is gone says nothing was allowed to be decided", async () => {
  mount(() => problem(404));
  expect(await screen.findByText(/This request is no longer valid/)).toBeTruthy();
});

test("a read that fails says nothing was allowed and tries again on request", async () => {
  let reads = 0;
  mount(() => {
    reads += 1;
    return reads === 1 ? problem(500) : json(lookup(organizations[0] as never));
  });
  expect(
    await screen.findByText(/Could not check the request\. Nothing was allowed\./),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(await screen.findByText(/Connect an app to Gremlet\?/)).toBeTruthy();
  expect(reads).toBe(2);
});

test("an answer that fails stays on the page", async () => {
  const { go } = mount((path) =>
    path === "/v1/oauth-requests/oar_1" ? json(lookup(organizations[0] as never)) : problem(500),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Deny" }));
  expect(await screen.findByText("Could not deny it. Try again.")).toBeTruthy();
  expect(go).not.toHaveBeenCalled();
});

test("a conflict says the request was decided or expired in the meantime, then reads it again", async () => {
  let reads = 0;
  mount((path) => {
    if (path === "/v1/oauth-requests/approve") return problem(409);
    reads += 1;
    return json(lookup(organizations[0] as never));
  });
  fireEvent.click(await screen.findByRole("button", { name: "Allow" }));
  expect(
    await screen.findByText(/decided or expired in the meantime\. Nothing was allowed\./),
  ).toBeTruthy();
  expect(reads).toBe(2);
});

test("a read in another organization that fails puts the choice back", async () => {
  mount((_path, organization) =>
    organization === "org_two" ? problem(500) : json(lookup(organizations[0] as never)),
  );
  fireEvent.click(await screen.findByRole("radio", { name: /Side Yard/ }));
  await waitFor(() =>
    expect(
      screen.getByText(/Could not check the request in Side Yard, so this is still for Gremlet HQ/),
    ).toBeTruthy(),
  );
});

test("the error pages carry no link and show only a host name from the address", () => {
  const i18n = setupI18n({ locale: "en", messages: { en: messages } });
  i18n.activate("en");
  const view = (error: string, host?: string) =>
    render(
      <I18nProvider i18n={i18n}>
        <ConsentRefused error={error} redirectHost={host} />
      </I18nProvider>,
    );
  view("redirect_mismatch", "signin.quill-apps.example.net");
  expect(screen.getByText("It asked to send you to signin.quill-apps.example.net.")).toBeTruthy();
  expect(document.querySelectorAll("a, button")).toHaveLength(0);
  cleanup();
  view("redirect_mismatch", "javascript:alert(1)//x.y");
  expect(document.querySelector("[data-refused-host]")).toBeNull();
  cleanup();
  view("anything else");
  expect(document.querySelector('[data-consent-error="unknown_client"]')).toBeTruthy();
});

test("a member who is signed out signs in on the page, which asks about the app afterwards", () => {
  const i18n = setupI18n({ locale: "en", messages: { en: messages } });
  i18n.activate("en");
  render(
    <I18nProvider i18n={i18n}>
      <ConsentPage request="oar_1" />
    </I18nProvider>,
  );
  expect(screen.getByRole("heading", { name: "Connect an app to Gremlet?" })).toBeTruthy();
  expect(screen.getByText(/Sign in here first\. Then this page asks about the app\./)).toBeTruthy();
  expect(screen.getByLabelText("Email")).toBeTruthy();
  expect(screen.getByLabelText("Password")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Sign in" })).toBeTruthy();
});

test("the return host is shown as the platform gives it, with no userinfo and an international name in its ASCII form", async () => {
  const international = lookup(organizations[0] as never);
  international.redirect_uri = "https://user:secret@bücher.example/callback";
  mount(() => json(international));
  const host = await screen.findByText("xn--bcher-kva.example");
  expect(host.hasAttribute("data-return-host")).toBe(true);
  expect(document.body.textContent).not.toContain("secret");
  expect(document.body.textContent).not.toContain("user:");
});

test("a request that stops waiting while the page is open turns to no longer valid by itself", async () => {
  const soon = lookup(organizations[0] as never);
  soon.expires_at = new Date(Date.now() + 150).toISOString();
  mount(() => json(soon));
  await screen.findByText(/“Gremlet Desktop”/);
  expect(
    await screen.findByText(/This request is no longer valid/, undefined, { timeout: 3000 }),
  ).toBeTruthy();
});
