import { type ApiCredentials, type components, createApiClient } from "@gremlet/api-client";
import { desktop } from "./api";

export type SessionInfo = components["schemas"]["SessionInfo"];

/** The bearer token lives in the keychain behind the Rust side and is read per request, never stored in the webview. */
export const desktopCredential: ApiCredentials = { kind: "bearer", getToken: desktop.apiToken };

async function problemMessage(response: Response): Promise<string> {
  try {
    const problem = (await response.json()) as { detail?: string; title?: string };
    return problem.detail ?? problem.title ?? `Request failed (${response.status}).`;
  } catch {
    return `Request failed (${response.status}).`;
  }
}

/** Sign in as a native client; the token goes to the Rust side and is not returned. */
export async function signInNative(
  origin: string,
  email: string,
  password: string,
): Promise<SessionInfo> {
  const response = await fetch(`${origin}/v1/sessions`, {
    method: "POST",
    credentials: "omit",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ email, password, client: "native", client_name: "Gremlet desktop" }),
  });
  if (!response.ok) throw new Error(await problemMessage(response));
  const { token, ...info } = (await response.json()) as components["schemas"]["SignedIn"];
  if (!token) throw new Error("The instance did not return a session token.");
  await desktop.storeApiToken(token);
  return info;
}

/** The current session, or null when signed out or the token was revoked. */
export async function loadSession(origin: string): Promise<SessionInfo | null> {
  if ((await desktop.apiToken()) === null) return null;
  const client = createApiClient({ baseUrl: origin, credential: desktopCredential });
  const { data, response } = await client.GET("/v1/session");
  if (response.status === 401) {
    await desktop.clearApiToken();
    return null;
  }
  if (!response.ok || !data) throw new Error(await problemMessage(response));
  return data;
}

/** Confirm the pairing this computer is showing, as the signed-in member. No code is typed: the app passes it on itself. */
export async function confirmPairing(
  origin: string,
  organizationId: components["schemas"]["OrganizationId"],
  code: string,
): Promise<components["schemas"]["Worker"]> {
  const client = createApiClient({ baseUrl: origin, credential: desktopCredential });
  const { data, response } = await client.POST("/v1/worker-pairings/confirm", {
    params: { header: { "Gremlet-Organization": organizationId } },
    body: { code },
  });
  if (!response.ok || !data) throw new Error(await problemMessage(response));
  return data;
}

export async function signOutNative(origin: string): Promise<void> {
  const client = createApiClient({ baseUrl: origin, credential: desktopCredential });
  await client.DELETE("/v1/session").catch(() => undefined);
  await desktop.clearApiToken();
}
