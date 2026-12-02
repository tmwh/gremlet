import { createFileRoute } from "@tanstack/react-router";
import { ProjectPage, type ProjectTab } from "../company/projects/project-page";

export const Route = createFileRoute("/_workspace/projects/$projectId")({
  validateSearch: (search): { tab?: ProjectTab } =>
    search.tab === "issues" ||
    search.tab === "context" ||
    search.tab === "workspace" ||
    search.tab === "settings"
      ? { tab: search.tab }
      : {},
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
          search: (previous) => ({ ...previous, tab: tab === "teams" ? undefined : tab }),
        })
      }
    />
  );
}
