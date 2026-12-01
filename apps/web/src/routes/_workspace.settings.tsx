import { createFileRoute } from "@tanstack/react-router";
import { useCompany } from "../company/queries";
import { InstanceSettings } from "../desktop/this-computer";
import { hostBridge } from "../host-bridge";
import { getInstanceUrl } from "../instance-config";
import { SecretSettings } from "../secrets/secret-settings";
import { SurfacePage } from "../surface-page";
import { surfaces } from "../surfaces";
import { OrganizationKeys, UnofficialClientSettings } from "../workers/organization-keys";

export const Route = createFileRoute("/_workspace/settings")({
  component: SettingsPage,
});

function SettingsPage() {
  const { scope } = useCompany();
  return (
    <>
      <SurfacePage surface={surfaces.settings}>
        {scope && (
          <div className="space-y-4">
            <SecretSettings scope={{ kind: "member" }} />
            <SecretSettings scope={{ kind: "organization" }} />
            <OrganizationKeys />
            <UnofficialClientSettings />
          </div>
        )}
      </SurfacePage>
      {hostBridge.isDesktop() ? (
        <div className="mx-auto w-full max-w-6xl px-5 pb-12 sm:px-9 lg:px-12">
          <InstanceSettings current={getInstanceUrl()?.origin} />
        </div>
      ) : null}
    </>
  );
}
