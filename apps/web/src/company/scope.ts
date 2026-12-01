import type { ApiSession } from "../api-session";

export const companyKey = (instance: URL, session: ApiSession) =>
  ["company", instance.origin, session.organizationId, session.memberId] as const;
