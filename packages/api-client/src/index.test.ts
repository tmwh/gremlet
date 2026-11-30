import { expect, test, vi } from "vitest";
import { type components, createApiClient } from "./index";

const baseUrl = "https://gremlet.example";
const organizationId = "org_00000000000000000000000000000001";
const params = { header: { "Gremlet-Organization": organizationId } };
const page = { items: [], next_cursor: null } satisfies components["schemas"]["IssuePage"];

test("the typed issue list serializes its organization and cursor and sends same-origin cookies", async () => {
  const transport = vi.fn<typeof fetch>().mockImplementation(async (input, init) => {
    const request = new Request(input, init);
    expect(request.url).toBe(`${baseUrl}/v1/issues?cursor=next`);
    expect(request.headers.get("Gremlet-Organization")).toBe(organizationId);
    expect(request.headers.has("Authorization")).toBe(false);
    expect(request.credentials).toBe("same-origin");
    expect(request.redirect).toBe("error");
    return Response.json(page);
  });
  const client = createApiClient({ baseUrl, credential: { kind: "cookie" }, transport });
  const { data } = await client.GET("/v1/issues", {
    params: { ...params, query: { cursor: "next" } },
  });
  expect(data).toEqual(page);
  expect(transport).toHaveBeenCalledOnce();
});

test("bearer mode reads the current token per request, never sends cookies, and parses problems", async () => {
  const getToken = vi
    .fn<() => Promise<string>>()
    .mockResolvedValueOnce("fixture-token-one")
    .mockResolvedValueOnce("fixture-token-two");
  const seen: (string | null)[] = [];
  const problem = {
    status: 401,
    code: "unauthenticated",
    title: "Unauthenticated",
    type: "about:blank",
  } satisfies components["schemas"]["Problem"];
  const transport = vi.fn<typeof fetch>().mockImplementation(async (input, init) => {
    const request = new Request(input, init);
    seen.push(request.headers.get("Authorization"));
    expect(request.credentials).toBe("omit");
    return Response.json(problem, {
      status: 401,
      headers: { "Content-Type": "application/problem+json" },
    });
  });
  const client = createApiClient({ baseUrl, credential: { kind: "bearer", getToken }, transport });
  const { error } = await client.GET("/v1/issues", { params });
  expect(error).toEqual(problem);
  await client.GET("/v1/issues", { params });
  expect(seen).toEqual(["Bearer fixture-token-one", "Bearer fixture-token-two"]);
});

test("an override cannot send the configured credential to a different origin", async () => {
  const getToken = vi.fn(() => "fixture-token");
  const transport = vi.fn<typeof fetch>();
  const client = createApiClient({ baseUrl, credential: { kind: "bearer", getToken }, transport });
  await expect(
    client.GET("/v1/issues", { params, baseUrl: "https://other.example" }),
  ).rejects.toThrow("configured instance");
  expect(getToken).not.toHaveBeenCalled();
  expect(transport).not.toHaveBeenCalled();
});
