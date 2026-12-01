import { createFileRoute } from "@tanstack/react-router";
import { MorePage } from "../phone/more-page";

export const Route = createFileRoute("/_workspace/more")({
  component: MorePage,
});
