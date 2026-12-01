import { afterEach, expect, test, vi } from "vitest";
import { createWebAuthApi, type SessionInfo, WebAuthError } from "./web-auth-api";

const instance = new URL("https://gremlet.example");
const timestamp = "2026-11-30T00:00:00Z";
const info: SessionInfo = {
  session: { id: "ses_test", kind: "web", created_at: timestamp, expires_at: timestamp },
  user: { id: "usr_test", email: "fixture@example.test", name: "Fixture", is_instance_admin: true },
  organizations: [
    {
      id: "org_test",
      member_id: "mem_test",
      name: "Fixture",
      slug: "fixture",
      issue_prefix: "FIX",
      role: "owner",
    },
  ],
};

function configureTransport(responses: Response[]) {
  const requests: Request[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn<typeof fetch>().mockImplementation(async (input, init) => {
      requests.push(new Request(input, init));
      const response = responses.shift();
      if (!response) throw new Error("Unexpected fixture request.");
      return response;
    }),
  );
  return { api: createWebAuthApi(instance), requests };
}

afterEach(() => vi.unstubAllGlobals());

test("startup restores the cookie session once the instance is set up", async () => {
  const { api, requests } = configureTransport([
    Response.json({ required: false }),
    Response.json(info),
  ]);
  await expect(api.load()).resolves.toEqual({ kind: "signed-in", info });
  expect(requests.map(({ url, credentials }) => [url, credentials])).toEqual([
    ["https://gremlet.example/v1/setup", "same-origin"],
    ["https://gremlet.example/v1/session", "same-origin"],
  ]);
});

test("startup on an instance waiting for setup asks for no session, so the first open has no 401", async () => {
  const { api, requests } = configureTransport([Response.json({ required: true })]);
  await expect(api.load()).resolves.toEqual({ kind: "setup" });
  expect(requests.map(({ url }) => new URL(url).pathname)).toEqual(["/v1/setup"]);
});

test("startup on a set-up instance without a session is signed out", async () => {
  const { api, requests } = configureTransport([
    Response.json({ required: false }),
    new Response(null, { status: 401 }),
  ]);
  await expect(api.load()).resolves.toEqual({ kind: "signed-out" });
  expect(requests.map(({ url }) => new URL(url).pathname)).toEqual(["/v1/setup", "/v1/session"]);
});

test("an unavailable session endpoint is not mistaken for signed out", async () => {
  const { api, requests } = configureTransport([
    Response.json({ required: false }),
    new Response(null, { status: 503 }),
  ]);
  await expect(api.load()).rejects.toMatchObject({ status: 503 });
  expect(requests).toHaveLength(2);
});

test("an unavailable setup endpoint is not mistaken for signed out", async () => {
  const { api, requests } = configureTransport([new Response(null, { status: 503 })]);
  await expect(api.load()).rejects.toMatchObject({ status: 503 });
  expect(requests).toHaveLength(1);
});

test("setup, sign-in, and sign-out use cookie mode and the web write header", async () => {
  const credentials = { email: "fixture@example.test", password: "test-only-password" };
  const setup = {
    ...credentials,
    setup_code: "fixture-code",
    name: "Fixture",
    organization: { name: "Fixture", slug: "fixture", issue_prefix: "FIX" },
  };
  const { api, requests } = configureTransport([
    Response.json({ ...info, token: null }, { status: 201 }),
    Response.json({ ...info, token: null }, { status: 201 }),
    new Response(null, { status: 204 }),
  ]);
  await expect(api.setUp(setup)).resolves.toEqual(info);
  await expect(api.signIn(credentials)).resolves.toEqual(info);
  await expect(api.signOut()).resolves.toBeUndefined();

  expect(requests.map((request) => [request.method, new URL(request.url).pathname])).toEqual([
    ["POST", "/v1/setup"],
    ["POST", "/v1/sessions"],
    ["DELETE", "/v1/session"],
  ]);
  for (const request of requests) {
    expect(request.headers.get("Gremlet-Client")).toBe("web");
    expect(request.headers.has("Authorization")).toBe(false);
    expect(request.credentials).toBe("same-origin");
  }
  expect(await requests[0]?.json()).toEqual({ ...setup, client: "web" });
  expect(await requests[1]?.json()).toEqual({ ...credentials, client: "web" });
});

test("a rejected sign-out does not masquerade as success", async () => {
  const { api } = configureTransport([new Response(null, { status: 403 })]);
  await expect(api.signOut()).rejects.toBeInstanceOf(WebAuthError);
});
