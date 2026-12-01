import { createFileRoute } from "@tanstack/react-router";
import { WorkersPage } from "../workers/workers-page";

export const Route = createFileRoute("/_workspace/workers/")({
  component: WorkersPage,
});
