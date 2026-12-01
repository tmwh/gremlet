import { createFileRoute } from "@tanstack/react-router";
import { TeamPage } from "../company/teams/teams-page";

export const Route = createFileRoute("/_workspace/teams/$teamId")({
  component: TeamRoute,
});

function TeamRoute() {
  const { teamId } = Route.useParams();
  return <TeamPage key={teamId} teamId={teamId} />;
}
