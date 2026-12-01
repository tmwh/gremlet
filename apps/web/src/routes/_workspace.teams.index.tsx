import { createFileRoute } from "@tanstack/react-router";
import { TeamsPage } from "../company/teams/teams-page";

export const Route = createFileRoute("/_workspace/teams/")({ component: TeamsPage });
