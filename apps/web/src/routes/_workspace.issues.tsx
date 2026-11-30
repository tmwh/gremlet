import { createFileRoute } from "@tanstack/react-router";
import { IssueListPage } from "../issue-list-page";

export const Route = createFileRoute("/_workspace/issues")({
  component: IssueListPage,
});
