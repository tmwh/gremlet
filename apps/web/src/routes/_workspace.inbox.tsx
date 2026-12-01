import { createFileRoute } from "@tanstack/react-router";
import { InboxPage } from "../inbox/inbox-page";

export const Route = createFileRoute("/_workspace/inbox")({
  component: InboxPage,
});
