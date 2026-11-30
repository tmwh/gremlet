import type { ApiCredentials, components } from "@gremlet/api-client";
import { createContext } from "react";

type Schemas = components["schemas"];

export type ApiSession = {
  organizationId: Schemas["OrganizationId"];
  memberId: Schemas["MemberId"];
  credential: ApiCredentials;
};

export const ApiSessionContext = createContext<ApiSession | null>(null);
