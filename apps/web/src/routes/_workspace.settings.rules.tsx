import { createFileRoute } from "@tanstack/react-router";
import { OrganizationRules } from "../company/rules/organization-rules";

export const Route = createFileRoute("/_workspace/settings/rules")({
  component: OrganizationRules,
});
