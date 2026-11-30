import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useMemo } from "react";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { hostBridge } from "../host-bridge";
import { getInstanceUrl } from "../instance-config";
import { useIssueStream } from "../issue-stream";
import { desktop } from "./api";
import { desktopCredential, loadSession } from "./session";

export const desktopSessionKey = (origin: string | undefined) => ["desktop", "session", origin];

/** The signed-in session of the desktop app, for the screens that read the API session context. */
export function useDesktopSession() {
  const origin = getInstanceUrl()?.origin;
  return useQuery({
    queryKey: desktopSessionKey(origin),
    queryFn: () => (origin ? loadSession(origin) : null),
    enabled: hostBridge.isDesktop() && origin !== undefined,
    retry: false,
  });
}

function DesktopStream({ instance, session }: { instance: URL; session: ApiSession }) {
  const queryClient = useQueryClient();
  useIssueStream(instance, session, () => {
    void desktop.clearApiToken();
    queryClient.setQueryData(desktopSessionKey(instance.origin), null);
  });
  return null;
}

export function DesktopSessionProvider({ children }: { children: ReactNode }) {
  const { data } = useDesktopSession();
  const organization = data?.organizations[0];
  const value = useMemo(
    () =>
      organization
        ? {
            organizationId: organization.id,
            memberId: organization.member_id,
            credential: desktopCredential,
          }
        : null,
    [organization],
  );
  if (!hostBridge.isDesktop()) return <>{children}</>;
  const instance = getInstanceUrl();
  return (
    <ApiSessionContext.Provider value={value}>
      {instance && value ? <DesktopStream instance={instance} session={value} /> : null}
      {children}
    </ApiSessionContext.Provider>
  );
}
