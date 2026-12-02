import { type components, createApiClient } from "@gremlet/api-client";
import { webCredential } from "../web-auth-api";

type S = components["schemas"];
export type ConsentRequest = S["OAuthRequest"];

/** A refusal of the platform, told apart only by its status. */
export class ConsentError extends Error {
  constructor(readonly status: number) {
    super(`Consent request failed (${status}).`);
  }
}

function call(origin: string, organizationId: string) {
  return {
    client: createApiClient({ baseUrl: origin, credential: webCredential }),
    header: { "Gremlet-Organization": organizationId },
  };
}

function answer<T>(result: { data?: T; response: Response }): T {
  if (!result.response.ok || result.data === undefined)
    throw new ConsentError(result.response.status);
  return result.data;
}

/** The app's request, as the organization sees it. Reading it changes nothing. */
export async function lookupConsent(origin: string, organizationId: string, id: string) {
  const { client, header } = call(origin, organizationId);
  return answer(
    await client.GET("/v1/oauth-requests/{id}", {
      params: { header, path: { id } },
      cache: "no-store",
    }),
  );
}

/** Grants exactly the listed scopes, in the organization the read showed. */
export async function approveConsent(origin: string, request: ConsentRequest, scopes: string[]) {
  const { client, header } = call(origin, request.organization.id);
  return answer(
    await client.POST("/v1/oauth-requests/approve", {
      params: { header },
      body: { id: request.id, organization_id: request.organization.id, scopes },
    }),
  );
}

export async function denyConsent(origin: string, request: ConsentRequest) {
  const { client, header } = call(origin, request.organization.id);
  return answer(
    await client.POST("/v1/oauth-requests/deny", {
      params: { header },
      body: { id: request.id },
    }),
  );
}
