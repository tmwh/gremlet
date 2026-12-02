import { createFileRoute } from "@tanstack/react-router";
import { TokensSettings } from "../tokens/tokens-settings";

export const Route = createFileRoute("/_workspace/settings/tokens")({
  component: TokensSettings,
});
