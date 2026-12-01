import type { ApiCredentials, components } from "@gremlet/api-client";
import { createContext } from "react";

type Schemas = components["schemas"];

export type ApiSession = {
  origin: string;
  organizationId: Schemas["OrganizationId"];
  memberId: Schemas["MemberId"];
  role?: Schemas["Role"];
  credential: ApiCredentials;
};

export const ApiSessionContext = createContext<ApiSession | null>(null);
