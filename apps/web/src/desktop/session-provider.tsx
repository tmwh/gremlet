import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useMemo } from "react";
import { ApiSessionContext } from "../api-session";
import { hostBridge } from "../host-bridge";
import { getInstanceUrl } from "../instance-config";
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
  return <ApiSessionContext.Provider value={value}>{children}</ApiSessionContext.Provider>;
}
