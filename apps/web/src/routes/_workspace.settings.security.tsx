import { createFileRoute } from "@tanstack/react-router";
import { UnofficialClientSettings } from "../workers/organization-keys";

export const Route = createFileRoute("/_workspace/settings/security")({
  component: UnofficialClientSettings,
});
