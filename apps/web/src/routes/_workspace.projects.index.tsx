import { createFileRoute } from "@tanstack/react-router";
import { ProjectsPage } from "../company/projects/projects-page";

export const Route = createFileRoute("/_workspace/projects/")({
  component: ProjectsPage,
});
