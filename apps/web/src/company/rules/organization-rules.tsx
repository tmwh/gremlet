import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { Plus } from "lucide-react";
import { useContext, useState } from "react";
import { ApiSessionContext } from "../../api-session";
import { useMembers } from "../../issue-view/queries";
import { useCompany } from "../queries";
import { RuleEditor } from "../teams/context-editors";
import { type Rule, useOrganizationRules, useProjectRules } from "../teams/context-queries";
import { loadModes, useAddressee } from "../teams/team-context";

/** Settings → Rules: the rules the organization owns, which every team inherits. */
export function OrganizationRules() {
  return <OwnedRules rules={useOrganizationRules()} />;
}

/** A project's Context tab: the rules the project owns, which its teams inherit. */
export function ProjectRules({ projectId }: { projectId: string }) {
  return <OwnedRules rules={useProjectRules(projectId)} projectId={projectId} />;
}

function OwnedRules({
  rules,
  projectId,
}: {
  rules: ReturnType<typeof useOrganizationRules>;
  projectId?: string;
}) {
  const { t, i18n } = useLingui();
  const addressee = useAddressee();
  const members = useMembers().data ?? [];
  const session = useContext(ApiSessionContext);
  const company = useCompany();
  const readOnly = company.role !== "owner" && company.role !== "admin";
  const [editing, setEditing] = useState<{ rule?: Rule } | null>(null);
  const memberName = (id?: string | null) =>
    id === session?.memberId
      ? t`You`
      : (members.find((member) => member.id === id)?.name ?? t`A member`);
  const listed = rules.data ?? [];

  return (
    <section
      aria-label={projectId ? t`Project rules` : t`Organization rules`}
      className="grid gap-3"
      data-organization-rules={projectId ? undefined : ""}
      data-project-rules={projectId ? "" : undefined}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-lg font-semibold">
          {projectId ? <Trans>Project rules</Trans> : <Trans>Organization rules</Trans>}
        </h2>
        {!readOnly && (
          <Button size="sm" variant="outline" onClick={() => setEditing({})}>
            <Plus aria-hidden />
            <Trans>New rule</Trans>
          </Button>
        )}
      </div>
      {readOnly && (
        <p className="text-sm text-muted-foreground" data-read-only>
          {projectId ? (
            <Trans>Only owners and admins can change the project’s rules.</Trans>
          ) : (
            <Trans>Only owners and admins can change the organization’s rules.</Trans>
          )}
        </p>
      )}
      <p className="text-sm text-muted-foreground">
        {projectId ? (
          <Trans>
            Every team in the project inherits these. A team can replace one with a rule of the same
            key, or switch one off for itself.
          </Trans>
        ) : (
          <Trans>
            Every team inherits these. A team or a project can replace one with a rule of the same
            key, and a team can switch one off for itself.
          </Trans>
        )}
      </p>
      {!rules.data ? (
        rules.isError ? (
          <p role="alert" className="text-sm">
            <Trans>Couldn’t load the organization’s rules.</Trans>
          </p>
        ) : (
          <Skeleton className="h-16 w-full" />
        )
      ) : listed.length === 0 ? (
        <p
          className="text-sm text-muted-foreground"
          data-organization-rules-empty={projectId ? undefined : ""}
          data-project-rules-empty={projectId ? "" : undefined}
        >
          {projectId ? (
            <Trans>The project owns no rules yet.</Trans>
          ) : (
            <Trans>The organization owns no rules yet.</Trans>
          )}
        </p>
      ) : (
        <ul className="divide-y rounded-lg border">
          {listed.map((rule) => (
            <li key={rule.id} data-rule={rule.key}>
              <button
                type="button"
                onClick={() => setEditing({ rule })}
                className="grid w-full gap-1.5 p-3 text-start outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring"
              >
                <span className="flex flex-wrap items-baseline justify-between gap-2">
                  <span className="font-mono text-sm break-all">{rule.key}</span>
                  <span className="text-xs text-muted-foreground">
                    v{rule.current_version} ·{" "}
                    {rule.version.author_run_id
                      ? t`a team`
                      : memberName(rule.version.author_member_id)}{" "}
                    · {i18n.date(new Date(rule.updated_at), { dateStyle: "medium" })}
                  </span>
                </span>
                <span className="text-sm text-muted-foreground">{rule.version.description}</span>
                <span className="flex flex-wrap gap-1.5">
                  {rule.archived_at ? (
                    <Badge variant="outline">
                      <Trans>Archived</Trans>
                    </Badge>
                  ) : (
                    <>
                      <Badge variant="secondary">{i18n._(loadModes[rule.version.load_mode])}</Badge>
                      <Badge variant="outline">{addressee(rule.version.selector)}</Badge>
                    </>
                  )}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {editing && (
        <RuleEditor
          projectId={projectId}
          rule={editing.rule && (listed.find(({ id }) => id === editing.rule?.id) ?? editing.rule)}
          readOnly={readOnly}
          memberName={memberName}
          onClose={() => setEditing(null)}
        />
      )}
    </section>
  );
}
