import { createFileRoute } from "@tanstack/react-router";
import { ConsentPage } from "../consent/consent-page";

export const Route = createFileRoute("/oauth/consent")({
  validateSearch: (search): { request?: string; error?: string; redirect_host?: string } => ({
    ...(typeof search.request === "string" && search.request ? { request: search.request } : {}),
    ...(typeof search.error === "string" ? { error: search.error } : {}),
    ...(typeof search.redirect_host === "string" ? { redirect_host: search.redirect_host } : {}),
  }),
  component: ConsentRoute,
});

function ConsentRoute() {
  const { request, error, redirect_host } = Route.useSearch();
  return <ConsentPage request={request} error={error} redirectHost={redirect_host} />;
}
