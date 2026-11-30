import { createFileRoute } from "@tanstack/react-router";
import { SurfacePage } from "../surface-page";
import { surfaces } from "../surfaces";

export const Route = createFileRoute("/_workspace/projects")({
  component: () => <SurfacePage surface={surfaces.projects} />,
});
