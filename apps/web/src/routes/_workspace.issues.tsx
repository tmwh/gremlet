import { createFileRoute } from "@tanstack/react-router";
import { IssueListPage } from "../issue-list-page";
import type { IssuePane } from "../issue-view/issue-view";

export const Route = createFileRoute("/_workspace/issues")({
  validateSearch: (search): { issue?: string; pane?: IssuePane } => ({
    ...(typeof search.issue === "string" && search.issue.trim()
      ? { issue: search.issue.trim() }
      : {}),
    ...(search.pane === "terminal" || search.pane === "session" ? { pane: search.pane } : {}),
  }),
  component: IssuesRoute,
});

function IssuesRoute() {
  const { issue, pane } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <IssueListPage
      reference={issue}
      pane={pane}
      onPane={(next) => void navigate({ search: (previous) => ({ ...previous, pane: next }) })}
    />
  );
}
