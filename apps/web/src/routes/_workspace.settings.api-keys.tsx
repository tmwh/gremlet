import { createFileRoute } from "@tanstack/react-router";
import { OrganizationKeys } from "../workers/organization-keys";

export const Route = createFileRoute("/_workspace/settings/api-keys")({
  component: OrganizationKeys,
});
