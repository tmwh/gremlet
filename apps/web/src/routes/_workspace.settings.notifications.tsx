import { createFileRoute } from "@tanstack/react-router";
import { NotificationSettings } from "../inbox/push-settings";

export const Route = createFileRoute("/_workspace/settings/notifications")({
  component: NotificationSettings,
});
