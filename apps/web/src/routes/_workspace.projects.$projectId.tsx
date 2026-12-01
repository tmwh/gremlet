import { createFileRoute } from "@tanstack/react-router";
import { ProjectPage } from "../company/projects/project-page";

export const Route = createFileRoute("/_workspace/projects/$projectId")({
  component: ProjectRoute,
});

function ProjectRoute() {
  const { projectId } = Route.useParams();
  return <ProjectPage projectId={projectId} />;
}
