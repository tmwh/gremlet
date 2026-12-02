import { createFileRoute } from "@tanstack/react-router";
import { RunGuardsSettings } from "../company/guards/run-guards";

export const Route = createFileRoute("/_workspace/settings/guards")({
  component: RunGuardsSettings,
});
