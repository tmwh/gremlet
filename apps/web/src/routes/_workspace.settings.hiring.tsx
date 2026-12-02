import { createFileRoute } from "@tanstack/react-router";
import { OrganizationHiringPolicy } from "../company/staffing/hiring-policy";

export const Route = createFileRoute("/_workspace/settings/hiring")({
  component: OrganizationHiringPolicy,
});
