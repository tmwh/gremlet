import { createFileRoute } from "@tanstack/react-router";
import { ClientAccess } from "../tokens/client-access";
import { UnofficialClientSettings } from "../workers/organization-keys";

export const Route = createFileRoute("/_workspace/settings/security")({
  component: Security,
});

function Security() {
  return (
    <div className="space-y-5">
      <ClientAccess />
      <UnofficialClientSettings />
    </div>
  );
}
