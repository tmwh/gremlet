import { type components, createApiClient } from "@gremlet/api-client";
import { webCredential } from "../web-auth-api";

type S = components["schemas"];
export type DeviceRequest = S["DeviceRequest"];
export type DeviceDecided = S["DeviceRequestDecided"];

/** A refusal of the platform, told apart only by its status. */
export class DeviceError extends Error {
  constructor(readonly status: number) {
    super(`Device request failed (${status}).`);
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
    throw new DeviceError(result.response.status);
  return result.data;
}

/** The sign-in waiting with this code, as the organization sees it. Reading it changes nothing. */
export async function lookupDevice(origin: string, organizationId: string, code: string) {
  const { client, header } = call(origin, organizationId);
  return answer(
    await client.POST("/v1/device-requests/lookup", {
      params: { header },
      body: { user_code: code },
      cache: "no-store",
    }),
  );
}

/** Grants exactly the listed scopes, in the organization the lookup showed. */
export async function approveDevice(
  origin: string,
  request: DeviceRequest,
  code: string,
  scopes: string[],
) {
  const { client, header } = call(origin, request.organization.id);
  return answer(
    await client.POST("/v1/device-requests/approve", {
      params: { header },
      body: { organization_id: request.organization.id, scopes, user_code: code },
    }),
  );
}

export async function denyDevice(origin: string, organizationId: string, code: string) {
  const { client, header } = call(origin, organizationId);
  return answer(
    await client.POST("/v1/device-requests/deny", {
      params: { header },
      body: { user_code: code },
    }),
  );
}
