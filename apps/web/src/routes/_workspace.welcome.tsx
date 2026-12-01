import { createFileRoute } from "@tanstack/react-router";
import { WelcomePage } from "../welcome/welcome-page";

export const Route = createFileRoute("/_workspace/welcome")({
  component: WelcomePage,
});
