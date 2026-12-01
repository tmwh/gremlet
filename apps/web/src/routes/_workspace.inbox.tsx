import { createFileRoute } from "@tanstack/react-router";
import { InboxPage, validateInboxSearch } from "../inbox/inbox-page";

export const Route = createFileRoute("/_workspace/inbox")({
  validateSearch: validateInboxSearch,
  component: InboxPage,
});
