import { createFileRoute } from "@tanstack/react-router";
import { TeamPage, type TeamTab } from "../company/teams/teams-page";

export const Route = createFileRoute("/_workspace/teams/$teamId")({
  validateSearch: (search): { tab?: TeamTab } =>
    search.tab === "queue" ||
    search.tab === "roster" ||
    search.tab === "context" ||
    search.tab === "settings"
      ? { tab: search.tab }
      : {},
  component: TeamRoute,
});

function TeamRoute() {
  const { teamId } = Route.useParams();
  const { tab } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <TeamPage
      key={teamId}
      teamId={teamId}
      tab={tab ?? "chat"}
      onTabChange={(tab) => void navigate({ search: { tab: tab === "chat" ? undefined : tab } })}
    />
  );
}
