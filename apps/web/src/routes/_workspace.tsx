import { createFileRoute } from "@tanstack/react-router";
import { Workspace } from "../workspace";

export const Route = createFileRoute("/_workspace")({ component: Workspace });
