import { createFileRoute } from "@tanstack/react-router";
import { ApprovalsPage } from "../company/approvals/approvals-page";

export const Route = createFileRoute("/_workspace/settings/approvals")({
  component: ApprovalsPage,
});
