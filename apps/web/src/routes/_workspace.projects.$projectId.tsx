import { createFileRoute } from "@tanstack/react-router";
import { ProjectPage } from "../company/projects/project-page";

export const Route = createFileRoute("/_workspace/projects/$projectId")({
  validateSearch: (search): { tab?: "workspace" } =>
    search.tab === "workspace" ? { tab: "workspace" } : {},
  component: ProjectRoute,
});

function ProjectRoute() {
  const { projectId } = Route.useParams();
  const { tab } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <ProjectPage
      projectId={projectId}
      tab={tab ?? "teams"}
      onTabChange={(tab) =>
        void navigate({
          search: (previous) => ({ ...previous, tab: tab === "workspace" ? tab : undefined }),
        })
      }
    />
  );
}
