import { createFileRoute } from "@tanstack/react-router";
import { IssueListPage } from "../issue-list-page";

export const Route = createFileRoute("/_workspace/issues")({
  validateSearch: (search): { issue?: string } =>
    typeof search.issue === "string" && search.issue.trim() ? { issue: search.issue.trim() } : {},
  component: IssuesRoute,
});

function IssuesRoute() {
  const { issue } = Route.useSearch();
  return <IssueListPage reference={issue} />;
}
