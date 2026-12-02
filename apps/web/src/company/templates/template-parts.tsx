import { Badge } from "@gremlet/ui/components/badge";
import { Trans } from "@lingui/react/macro";
import { sentence } from "../../issue-view/terminal-access";
import { type Template, TemplateRefusal } from "./template-api";

export const reason = (error: unknown) =>
  error instanceof TemplateRefusal && error.message ? sentence(error.message) : "";

export function TemplateMark({ template }: { template: Template }) {
  return template.archived_at ? (
    <Badge variant="outline">
      <Trans>Archived</Trans>
    </Badge>
  ) : template.source === "builtin" ? (
    <Badge variant="secondary">
      <Trans>Built in</Trans>
    </Badge>
  ) : template.source === "imported" ? (
    <Badge variant="outline">
      <Trans>Imported</Trans>
    </Badge>
  ) : (
    <Badge variant="outline">
      <Trans>Yours</Trans>
    </Badge>
  );
}
