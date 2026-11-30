import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { confirmPairing, loadSession, signInNative } from "./session";

const origin = "https://gremlet.example";
const storage = new Map<string, string>();
const invoke = vi.fn();
const fetchMock = vi.fn();
let token: string | null = null;

beforeEach(() => {
  storage.clear();
  token = null;
  invoke.mockReset();
  invoke.mockImplementation(async (command: string, args?: { token?: string }) => {
    if (command === "api_token") return token;
    if (command === "store_api_token") token = args?.token ?? null;
    if (command === "clear_api_token") token = null;
    return null;
  });
  fetchMock.mockReset();
  vi.stubGlobal("isTauri", true);
  vi.stubGlobal("fetch", fetchMock);
  vi.stubGlobal("window", {
    location: { origin: "tauri://localhost" },
    localStorage: {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: (key: string, value: string) => storage.set(key, value),
      removeItem: (key: string) => storage.delete(key),
    },
    __TAURI_INTERNALS__: { invoke },
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

const info = {
  session: { id: "ses_1" },
  user: { id: "usr_1", email: "a@b.c" },
  organizations: [{ id: "org_1", member_id: "mem_1" }],
};

test("signing in sends client native and keeps the token only on the Rust side", async () => {
  fetchMock.mockResolvedValueOnce(Response.json({ ...info, token: "secret" }, { status: 201 }));
  const result = await signInNative(origin, "a@b.c", "pw");
  const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit];
  expect(url).toBe(`${origin}/v1/sessions`);
  expect(init.credentials).toBe("omit");
  expect(JSON.parse(init.body as string)).toMatchObject({ client: "native", email: "a@b.c" });
  expect(token).toBe("secret");
  expect(JSON.stringify(result)).not.toContain("secret");
  expect(storage.size).toBe(0);
});

test("a refused sign-in shows the server's message and stores nothing", async () => {
  fetchMock.mockResolvedValueOnce(
    Response.json({ code: "unauthenticated", detail: "Wrong email or password." }, { status: 401 }),
  );
  await expect(signInNative(origin, "a@b.c", "bad")).rejects.toThrow("Wrong email or password.");
  expect(token).toBeNull();
});

test("a revoked token is forgotten and reads as signed out", async () => {
  expect(await loadSession(origin)).toBeNull();
  expect(fetchMock).not.toHaveBeenCalled();
  token = "stale";
  fetchMock.mockResolvedValueOnce(Response.json({ code: "unauthenticated" }, { status: 401 }));
  expect(await loadSession(origin)).toBeNull();
  expect(token).toBeNull();
});

test("confirming a pairing sends the bearer token, the organization, and the code", async () => {
  token = "secret";
  fetchMock.mockResolvedValueOnce(Response.json({ id: "wrk_1" }, { status: 201 }));
  await confirmPairing(origin, "org_1" as never, "K7Q4-MXAB");
  const request = fetchMock.mock.calls[0]?.[0] as Request;
  const init = fetchMock.mock.calls[0]?.[1] as RequestInit;
  expect(request.url).toBe(`${origin}/v1/worker-pairings/confirm`);
  expect(new Headers(init.headers).get("Authorization")).toBe("Bearer secret");
  expect(request.headers.get("Gremlet-Organization")).toBe("org_1");
  expect(await request.json()).toEqual({ code: "K7Q4-MXAB" });
});
