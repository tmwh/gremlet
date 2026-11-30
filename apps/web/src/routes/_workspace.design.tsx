import { createFileRoute } from "@tanstack/react-router";
import { DesignReference } from "../design-reference";

export const Route = createFileRoute("/_workspace/design")({ component: DesignReference });
