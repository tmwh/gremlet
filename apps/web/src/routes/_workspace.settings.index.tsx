import { createFileRoute } from "@tanstack/react-router";
import { InstanceSettings } from "../desktop/this-computer";
import { hostBridge } from "../host-bridge";
import { getInstanceUrl } from "../instance-config";
import { SecretSettings } from "../secrets/secret-settings";

export const Route = createFileRoute("/_workspace/settings/")({
  component: () => (
    <div className="space-y-4">
      <SecretSettings scope={{ kind: "member" }} />
      <SecretSettings scope={{ kind: "organization" }} />
      {hostBridge.isDesktop() ? <InstanceSettings current={getInstanceUrl()?.origin} /> : null}
    </div>
  ),
});
