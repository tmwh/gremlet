import { createFileRoute } from "@tanstack/react-router";
import { DrivePage } from "../drive/drive-page";

const positive = (value: unknown) =>
  typeof value === "number" && Number.isInteger(value) && value > 0 ? value : undefined;

export const Route = createFileRoute("/_workspace/drive/$")({
  validateSearch: (search): { version?: number; history?: true; deleted?: true } => ({
    ...(positive(search.version) ? { version: positive(search.version) } : {}),
    ...(search.history === true || search.history === "true" ? { history: true as const } : {}),
    ...(search.deleted === true || search.deleted === "true" ? { deleted: true as const } : {}),
  }),
  component: DriveRoute,
});

function DriveRoute() {
  return <DrivePage search={Route.useSearch()} />;
}
