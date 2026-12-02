import { createFileRoute } from "@tanstack/react-router";
import { DevicePage } from "../device/device-page";

export const Route = createFileRoute("/device")({
  validateSearch: (search): { code?: string } =>
    typeof search.code === "string" && search.code.trim() ? { code: search.code.trim() } : {},
  component: DeviceRoute,
});

function DeviceRoute() {
  const { code } = Route.useSearch();
  return <DevicePage code={code} />;
}
