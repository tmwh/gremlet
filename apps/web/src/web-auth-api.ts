import { type ApiCredentials, type components, createApiClient } from "@gremlet/api-client";

type Schemas = components["schemas"];
export type SessionInfo = Schemas["SessionInfo"];
export type SetupFields = Omit<Schemas["SetupInput"], "client" | "client_name">;
export type SignInFields = Omit<Schemas["SignInInput"], "client" | "client_name">;
export type InvitationPreview = Schemas["InvitationPreview"];
export type AcceptInvitationFields = Omit<
  Schemas["AcceptInvitationInput"],
  "client" | "client_name"
>;

export type WebAuthState =
  | { kind: "setup" }
  | { kind: "signed-out" }
  | { kind: "signed-in"; info: SessionInfo };

export const webCredential = { kind: "cookie" } satisfies ApiCredentials;

export class WebAuthError extends Error {
  constructor(readonly status: number) {
    super(`Authentication request failed (${status}).`);
    this.name = "WebAuthError";
  }
}

export function createWebAuthApi(instance: URL) {
  const client = createApiClient({ baseUrl: instance.origin, credential: webCredential });

  return {
    async load(signal?: AbortSignal): Promise<WebAuthState> {
      const setup = await client.GET("/v1/setup", { signal, cache: "no-store" });
      if (!setup.response.ok || !setup.data) throw new WebAuthError(setup.response.status);
      if (setup.data.required) return { kind: "setup" };

      const session = await client.GET("/v1/session", { signal, cache: "no-store" });
      if (session.response.ok && session.data) {
        return { kind: "signed-in", info: session.data };
      }
      if (session.response.status !== 401) throw new WebAuthError(session.response.status);
      return { kind: "signed-out" };
    },
    async signIn(fields: SignInFields): Promise<SessionInfo> {
      const { response, data } = await client.POST("/v1/sessions", {
        body: { ...fields, client: "web" },
      });
      return sessionInfo(response, data);
    },
    async setUp(fields: SetupFields): Promise<SessionInfo> {
      const { response, data } = await client.POST("/v1/setup", {
        body: { ...fields, client: "web" },
      });
      return sessionInfo(response, data);
    },
    /** What an invitation link offers, or null when it is unknown, used, revoked, or expired. */
    async previewInvitation(
      token: string,
      signal?: AbortSignal,
    ): Promise<InvitationPreview | null> {
      const { response, data } = await client.POST("/v1/invitations/preview", {
        body: { token },
        signal,
        cache: "no-store",
      });
      if (response.status === 404) return null;
      if (!response.ok || !data) throw new WebAuthError(response.status);
      return data;
    },
    async acceptInvitation(fields: AcceptInvitationFields): Promise<SessionInfo> {
      const { response, data } = await client.POST("/v1/invitations/accept", {
        body: { ...fields, client: "web" },
      });
      return sessionInfo(response, data);
    },
    async signOut(): Promise<void> {
      const { response } = await client.DELETE("/v1/session");
      if (!response.ok && response.status !== 401) throw new WebAuthError(response.status);
    },
  };
}

function sessionInfo(response: Response, data: Schemas["SignedIn"] | undefined): SessionInfo {
  if (!response.ok || !data) throw new WebAuthError(response.status);
  const { session, user, organizations } = data;
  return { session, user, organizations };
}
