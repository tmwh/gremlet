import createClient from "openapi-fetch";
import type { paths } from "./schema.gen";

export type { components, operations, paths } from "./schema.gen";

export type ApiCredentials =
  | { kind: "cookie" }
  | { kind: "bearer"; getToken: () => string | null | Promise<string | null> };

export async function resolveApiCredentials(credential: ApiCredentials): Promise<{
  credentials: "same-origin" | "omit";
  headers?: { Authorization: string };
}> {
  if (credential.kind === "cookie") return { credentials: "same-origin" };
  const token = await credential.getToken();
  if (!token) throw new Error("No bearer session is available.");
  return { credentials: "omit", headers: { Authorization: `Bearer ${token}` } };
}

export function createApiClient({
  baseUrl,
  credential,
  transport = globalThis.fetch,
}: {
  baseUrl: string;
  credential: ApiCredentials;
  transport?: typeof fetch;
}) {
  const origin = new URL(baseUrl).origin;
  return createClient<paths>({
    baseUrl,
    fetch: async (request) => {
      if (new URL(request.url).origin !== origin) {
        throw new TypeError("The API request must target the configured instance.");
      }
      const auth = await resolveApiCredentials(credential);
      const headers = new Headers(request.headers);
      headers.delete("Authorization");
      if (auth.headers) headers.set("Authorization", auth.headers.Authorization);
      if (
        credential.kind === "cookie" &&
        ["POST", "PUT", "PATCH", "DELETE"].includes(request.method)
      ) {
        headers.set("Gremlet-Client", "web");
      }
      return transport(request, { credentials: auth.credentials, headers, redirect: "error" });
    },
  });
}
