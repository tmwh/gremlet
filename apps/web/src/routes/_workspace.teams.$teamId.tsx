import { createFileRoute } from "@tanstack/react-router";
import { TeamPage, type TeamTab } from "../company/teams/teams-page";

export const Route = createFileRoute("/_workspace/teams/$teamId")({
  validateSearch: (search): { tab?: TeamTab } =>
    search.tab === "queue" || search.tab === "settings" ? { tab: search.tab } : {},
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
      tab={tab ?? "roster"}
      onTabChange={(tab) => void navigate({ search: { tab: tab === "roster" ? undefined : tab } })}
    />
  );
}
