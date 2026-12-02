import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { TemplatesPage } from "../company/templates/templates-page";

export const Route = createFileRoute("/_workspace/settings/templates")({
  validateSearch: (search): { template?: string } =>
    typeof search.template === "string" ? { template: search.template } : {},
  component: Templates,
});

function Templates() {
  const { template } = Route.useSearch();
  const navigate = useNavigate();
  return (
    <TemplatesPage
      selected={template}
      onSelect={(slug) => void navigate({ to: "/settings/templates", search: { template: slug } })}
    />
  );
}
