import { createFileRoute } from "@tanstack/react-router";
import { type GitHubOutcome, GitHubSettings } from "../github/github-settings";

export const Route = createFileRoute("/_workspace/settings/github")({
  validateSearch: (search: Record<string, unknown>): GitHubOutcome => ({
    github: typeof search.github === "string" ? search.github : undefined,
    reason: typeof search.reason === "string" ? search.reason : undefined,
  }),
  component: GitHubSettingsRoute,
});

function GitHubSettingsRoute() {
  return <GitHubSettings outcome={Route.useSearch()} />;
}
