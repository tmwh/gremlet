import { useQuery, useQueryClient } from "@tanstack/react-query";
import { createContext, type ReactNode, useCallback, useContext, useMemo, useState } from "react";
import { type ApiSession, ApiSessionContext } from "./api-session";
import { hostBridge } from "./host-bridge";
import { forgetThisDevice } from "./inbox/push-device";
import { getInstanceUrl } from "./instance-config";
import { useIssueStream } from "./issue-stream";
import {
  type AcceptInvitationFields,
  createWebAuthApi,
  type InvitationPreview,
  type SessionInfo,
  type SetupFields,
  type SignInFields,
  WebAuthError,
  type WebAuthState,
  webCredential,
} from "./web-auth-api";

type WebAuth = {
  state: WebAuthState | { kind: "loading" } | { kind: "error" };
  signIn: (fields: SignInFields) => Promise<void>;
  setUp: (fields: SetupFields) => Promise<void>;
  previewInvitation: (token: string, signal?: AbortSignal) => Promise<InvitationPreview | null>;
  acceptInvitation: (fields: AcceptInvitationFields) => Promise<void>;
  signOut: () => Promise<void>;
  retry: () => void;
};

const WebAuthContext = createContext<WebAuth | null>(null);

export function useWebAuth() {
  return useContext(WebAuthContext);
}

export function WebAuthProvider({ children }: { children: ReactNode }) {
  const [instance] = useState(() => (hostBridge.isDesktop() ? null : getInstanceUrl()));
  if (!instance) return children;
  return <BrowserSession instance={instance}>{children}</BrowserSession>;
}

function BrowserSession({ instance, children }: { instance: URL; children: ReactNode }) {
  const queryClient = useQueryClient();
  const api = useMemo(() => createWebAuthApi(instance), [instance]);
  const key = useMemo(() => ["web-session", instance.origin] as const, [instance]);
  const query = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => api.load(signal),
    retry: false,
    staleTime: Infinity,
  });

  const info = query.data?.kind === "signed-in" ? query.data.info : null;
  const membership = info?.organizations[0];
  const apiSession = useMemo<ApiSession | null>(
    () =>
      membership
        ? {
            origin: instance.origin,
            organizationId: membership.id,
            memberId: membership.member_id,
            role: membership.role,
            credential: webCredential,
          }
        : null,
    [instance.origin, membership],
  );

  const clearSession = useCallback(() => {
    queryClient.setQueryData<WebAuthState>(key, { kind: "signed-out" });
    void queryClient.cancelQueries({ queryKey: ["issues", instance.origin] });
    queryClient.removeQueries({ queryKey: ["issues", instance.origin] });
    queryClient.removeQueries({ queryKey: ["company", instance.origin] });
  }, [instance, key, queryClient]);

  useIssueStream(instance, apiSession, () => {
    if (apiSession) void forgetThisDevice(instance, apiSession);
    clearSession();
  });

  function setSession(result: SessionInfo) {
    queryClient.setQueryData<WebAuthState>(
      key,
      (): WebAuthState => ({
        kind: "signed-in",
        info: result,
      }),
    );
  }

  const auth: WebAuth = {
    state: query.data ?? (query.isError ? { kind: "error" } : { kind: "loading" }),
    signIn: async (fields) => setSession(await api.signIn(fields)),
    setUp: async (fields) => {
      try {
        setSession(await api.setUp(fields));
      } catch (error) {
        if (error instanceof WebAuthError && error.status === 409) void query.refetch();
        throw error;
      }
    },
    previewInvitation: (token, signal) => api.previewInvitation(token, signal),
    acceptInvitation: async (fields) => setSession(await api.acceptInvitation(fields)),
    signOut: async () => {
      if (apiSession) await forgetThisDevice(instance, apiSession);
      await api.signOut();
      clearSession();
    },
    retry: () => {
      void query.refetch();
    },
  };

  return (
    <WebAuthContext.Provider value={auth}>
      <ApiSessionContext.Provider value={apiSession}>{children}</ApiSessionContext.Provider>
    </WebAuthContext.Provider>
  );
}
