import { createFileRoute } from "@tanstack/react-router";
import { InstanceSettings } from "../desktop/this-computer";
import { hostBridge } from "../host-bridge";
import { getInstanceUrl } from "../instance-config";
import { SurfacePage } from "../surface-page";
import { surfaces } from "../surfaces";

export const Route = createFileRoute("/_workspace/settings")({
  component: () => (
    <>
      <SurfacePage surface={surfaces.settings} />
      {hostBridge.isDesktop() ? (
        <div className="mx-auto w-full max-w-6xl px-5 pb-12 sm:px-9 lg:px-12">
          <InstanceSettings current={getInstanceUrl()?.origin} />
        </div>
      ) : null}
    </>
  ),
});
