import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { Download, Plus, Upload } from "lucide-react";
import { useState } from "react";
import { useMembers } from "../../issue-view/queries";
import { useTeams } from "../queries";
import { accessLabels, harnessLabels } from "../teams/fields";
import { Gremlin } from "../teams/gremlin";
import { HireDialog, useCanAddTeam } from "../teams/hire-dialog";
import { ChildEntries } from "./child-entries";
import { ImportDialog } from "./import-dialog";
import {
  type AgentSpec,
  type Template,
  type TemplateDetail,
  useTemplate,
  useTemplateActions,
  useTemplates,
} from "./template-api";
import { reason, TemplateMark } from "./template-parts";

// Settings → Team templates: the organization's templates, one opened beside the list with its
// tree, what is in it and its versions, and import, export, hire and archive.
export function TemplatesPage({
  selected,
  onSelect,
}: {
  selected?: string;
  onSelect: (slug: string | undefined) => void;
}) {
  const canManage = useCanAddTeam();
  const templates = useTemplates(true);
  const [importing, setImporting] = useState(false);
  const list = templates.data ?? [];
  const active = list.filter((template) => !template.archived_at);
  const archived = list.filter((template) => template.archived_at);
  const current = selected ?? active[0]?.slug;

  if (!templates.data) {
    return templates.isError ? (
      <div className="flex flex-wrap items-center gap-3">
        <p role="alert" className="text-sm text-muted-foreground">
          <Trans>Could not load the templates.</Trans>
        </p>
        <Button variant="outline" onClick={() => void templates.refetch()}>
          <Trans>Try again</Trans>
        </Button>
      </div>
    ) : (
      <p role="status" className="text-sm text-muted-foreground">
        <Trans>Loading templates…</Trans>
      </p>
    );
  }

  const row = (template: Template) => (
    <li key={template.slug}>
      <button
        type="button"
        aria-current={template.slug === current ? "true" : undefined}
        onClick={() => onSelect(template.slug)}
        className="flex w-full min-w-0 items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-sm hover:bg-accent/50 aria-[current=true]:bg-accent"
      >
        <Gremlin seed={template.slug} />
        <span className="min-w-0 flex-1">
          <span className="block font-medium wrap-anywhere">{template.name}</span>
          <span className="block text-xs text-muted-foreground">
            <Trans>version {template.current_version}</Trans>
          </span>
        </span>
        <TemplateMark template={template} />
      </button>
    </li>
  );

  return (
    <div className="grid grid-cols-1 gap-6 md:grid-cols-[18rem_1fr]" data-templates>
      <div className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="font-display text-xl tracking-tight">
            <Trans>Team templates</Trans>
          </h2>
          {canManage && (
            <Button variant="outline" size="sm" onClick={() => setImporting(true)}>
              <Upload aria-hidden />
              <Trans>Import a template file</Trans>
            </Button>
          )}
        </div>
        {active.every((template) => template.source === "builtin") && (
          <p className="text-xs text-muted-foreground">
            <Trans>
              These come with Gremlet. Save one of your teams as a template to make your own.
            </Trans>
          </p>
        )}
        <ul className="space-y-1" aria-label="Templates">
          {active.map(row)}
        </ul>
        {archived.length > 0 && (
          <details className="rounded-lg border">
            <summary className="cursor-pointer px-3 py-2 text-sm font-medium">
              <Trans>Archived</Trans>
            </summary>
            <ul className="space-y-1 p-1 opacity-70">{archived.map(row)}</ul>
          </details>
        )}
      </div>
      {current ? (
        <TemplateView key={current} slug={current} canManage={canManage} />
      ) : (
        <p className="text-sm text-muted-foreground">
          <Trans>No templates yet.</Trans>
        </p>
      )}
      {importing && (
        <ImportDialog
          open
          onOpenChange={setImporting}
          onOpen={(slug) => {
            setImporting(false);
            onSelect(slug);
          }}
        />
      )}
    </div>
  );
}

function TemplateView({ slug, canManage }: { slug: string; canManage: boolean }) {
  const { t, i18n } = useLingui();
  const [version, setVersion] = useState<number>();
  const detail = useTemplate(slug, version);
  const templates = useTemplates(true).data ?? [];
  const teams = useTeams().data ?? [];
  const members = useMembers().data ?? [];
  const [dialog, setDialog] = useState<"hire" | "export" | "archive">();

  if (!detail.data) {
    return detail.isError ? (
      <p role="alert" className="text-sm text-muted-foreground">
        <Trans>Could not load this template.</Trans>
      </p>
    ) : (
      <p role="status" className="text-sm text-muted-foreground">
        <Trans>Loading the template…</Trans>
      </p>
    );
  }
  const template = detail.data;
  const shown = template.version;
  const nameOf = (child: string) => templates.find((entry) => entry.slug === child)?.name ?? child;
  const teamName = (id: string) => teams.find((team) => team.id === id)?.name;
  const isCurrent = shown.version === template.current_version;
  const editable = canManage && template.source !== "builtin" && isCurrent && !template.archived_at;

  return (
    <article className="min-w-0 space-y-6" data-template={template.slug}>
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 space-y-1">
          <h2 className="flex flex-wrap items-center gap-2 font-display text-2xl tracking-tight">
            {template.name}
            <TemplateMark template={template} />
          </h2>
          <p className="text-sm text-muted-foreground">
            <span className="font-mono">{template.slug}</span> ·{" "}
            {isCurrent ? (
              <Trans>version {shown.version}, the current one</Trans>
            ) : (
              <Trans>
                version {shown.version}; the current one is {template.current_version}
              </Trans>
            )}
          </p>
          {template.description && <p className="max-w-prose text-sm">{template.description}</p>}
        </div>
        <div className="flex flex-wrap gap-2">
          {canManage && !template.archived_at && isCurrent && (
            <Button onClick={() => setDialog("hire")}>
              <Plus aria-hidden />
              <Trans>Hire…</Trans>
            </Button>
          )}
          <Button variant="outline" onClick={() => setDialog("export")}>
            <Download aria-hidden />
            <Trans>Export</Trans>
          </Button>
          {canManage && template.source !== "builtin" && (
            <TemplateArchiveButton template={template} onArchive={() => setDialog("archive")} />
          )}
        </div>
      </header>

      <section className="space-y-2" aria-labelledby={`${slug}-tree`}>
        <h3 id={`${slug}-tree`} className="font-medium">
          <Trans>Tree</Trans>
        </h3>
        {editable ? (
          <ChildEntries key={shown.version} template={template} />
        ) : (
          <ul className="divide-y rounded-lg border text-sm" data-template-tree>
            <li className="flex items-center gap-2.5 px-3 py-2">
              <Gremlin seed={template.slug} />
              <span className="font-medium">{shown.node.name}</span>
              <span className="text-xs text-muted-foreground">
                {i18n._(harnessLabels[shown.node.harness])}
              </span>
            </li>
            {shown.children.map((child) => (
              <li
                key={child.key}
                className="flex flex-wrap items-center gap-x-2 gap-y-1 py-2 ps-10 pe-3"
                data-child={child.key}
              >
                <span className="font-medium">{nameOf(child.template)}</span>
                <span className="text-xs text-muted-foreground">
                  <Trans>version {child.version}</Trans>
                  {child.latest_version > child.version && (
                    <>
                      {" · "}
                      <Trans>version {child.latest_version} exists</Trans>
                    </>
                  )}
                </span>
                <span className="text-xs text-muted-foreground">
                  ·{" "}
                  <Trans>
                    {child.min_standing} at the start · up to {child.max_total}
                  </Trans>
                </span>
                <span className="text-xs text-muted-foreground">
                  ·{" "}
                  {child.project === "own" ? (
                    <Trans>in its own project</Trans>
                  ) : (
                    <Trans>in the parent's project</Trans>
                  )}
                </span>
              </li>
            ))}
          </ul>
        )}
        <p className="text-xs text-muted-foreground">
          {shown.children.length ? (
            <Trans>
              Hiring it hires the team at the top and, under it, the number of each team it starts
              with. The team at the top may hire more of each, up to the number shown.
            </Trans>
          ) : (
            <Trans>This template hires one team.</Trans>
          )}
          {template.source === "builtin" && (
            <>
              {" "}
              <Trans>
                A built-in template cannot be changed: save a team hired from it as a template of
                your own to change it.
              </Trans>
            </>
          )}
        </p>
      </section>

      <section className="space-y-2" aria-labelledby={`${slug}-in`}>
        <h3 id={`${slug}-in`} className="font-medium">
          <Trans>In it</Trans>
        </h3>
        <dl className="grid gap-x-4 gap-y-2 text-sm sm:grid-cols-[10rem_1fr]" data-template-node>
          {shown.node.purpose && (
            <>
              <dt className="text-muted-foreground">
                <Trans>What it is for</Trans>
              </dt>
              <dd>{shown.node.purpose}</dd>
            </>
          )}
          <dt className="text-muted-foreground">
            <Trans>Harness</Trans>
          </dt>
          <dd>{i18n._(harnessLabels[shown.node.harness])}</dd>
          <dt className="text-muted-foreground">
            <Trans>Agents</Trans>
          </dt>
          <dd>
            <ul className="space-y-1">
              {[shown.node.lead, ...(shown.node.roster ?? [])].map((agent, index) => (
                <AgentLine key={agent.handle ?? agent.name} agent={agent} lead={index === 0} />
              ))}
            </ul>
          </dd>
          <dt className="text-muted-foreground">
            <Trans>Repository</Trans>
          </dt>
          <dd>
            {shown.node.repo_access ? i18n._(accessLabels[shown.node.repo_access]) : t`Not stated`}
          </dd>
          <dt className="text-muted-foreground">
            <Trans>What it may do</Trans>
          </dt>
          <dd>
            {shown.node.grants?.length
              ? shown.node.grants
                  .map((grant) =>
                    grant.scope ? `${grant.capability}: ${grant.scope}` : grant.capability,
                  )
                  .join(", ")
              : t`What every team may do`}
          </dd>
          {!!shown.node.rules?.length && (
            <>
              <dt className="text-muted-foreground">
                <Trans>Rules</Trans>
              </dt>
              <dd>
                <ul className="space-y-0.5">
                  {shown.node.rules.map((rule) => (
                    <li key={rule.key}>
                      <span className="font-mono text-xs">{rule.key}</span> · {rule.description}
                    </li>
                  ))}
                </ul>
              </dd>
            </>
          )}
          {shown.project && (
            <>
              <dt className="text-muted-foreground">
                <Trans>Project</Trans>
              </dt>
              <dd>
                <Trans>
                  A new project of its own, {shown.project.name} ({shown.project.key})
                </Trans>
              </dd>
            </>
          )}
        </dl>
        <p className="text-xs text-muted-foreground">
          <Trans>
            A template never holds secrets, memory, issues, sessions, the worker it runs on or who
            pays for it.
          </Trans>
        </p>
      </section>

      <section className="space-y-2" aria-labelledby={`${slug}-versions`}>
        <h3 id={`${slug}-versions`} className="font-medium">
          <Trans>Versions</Trans>
        </h3>
        <ol className="divide-y rounded-lg border text-sm" data-template-versions>
          {[...template.versions]
            .sort((a, b) => b.version - a.version)
            .map((entry) => {
              const by = members.find((member) => member.id === entry.published_by_member_id)?.name;
              const hired = entry.team_ids.flatMap((id) => teamName(id) ?? []);
              return (
                <li
                  key={entry.version}
                  className="space-y-0.5 px-3 py-2"
                  data-version={entry.version}
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      className="font-medium hover:underline"
                      aria-pressed={entry.version === shown.version}
                      onClick={() =>
                        setVersion(
                          entry.version === template.current_version ? undefined : entry.version,
                        )
                      }
                    >
                      <Trans>Version {entry.version}</Trans>
                    </button>
                    {entry.version === template.current_version && (
                      <Badge variant="secondary">
                        <Trans>Current</Trans>
                      </Badge>
                    )}
                    <span className="text-xs text-muted-foreground">
                      {entry.published_at
                        ? by
                          ? t`Published ${i18n.date(entry.published_at, { dateStyle: "medium" })} by ${by}`
                          : t`Published ${i18n.date(entry.published_at, { dateStyle: "medium" })}`
                        : t`Comes with Gremlet`}
                    </span>
                  </div>
                  {entry.note && <p className="text-muted-foreground">{entry.note}</p>}
                  <p className="text-xs text-muted-foreground" data-version-hired>
                    {entry.team_ids.length ? (
                      <>
                        <Plural
                          value={entry.team_ids.length}
                          one="# team hired from it"
                          other="# teams hired from it"
                        />
                        {hired.length > 0 && `: ${hired.join(", ")}`}
                      </>
                    ) : (
                      <Trans>Not hired</Trans>
                    )}
                  </p>
                </li>
              );
            })}
        </ol>
      </section>

      {dialog === "hire" && (
        <HireDialog open onOpenChange={() => setDialog(undefined)} template={template.slug} />
      )}
      {dialog === "export" && (
        <ExportDialog template={template} onClose={() => setDialog(undefined)} />
      )}
      {dialog === "archive" && (
        <ArchiveDialog template={template} onClose={() => setDialog(undefined)} />
      )}
    </article>
  );
}

function AgentLine({ agent, lead }: { agent: AgentSpec; lead: boolean }) {
  const { t } = useLingui();
  const parts = [
    agent.role_description || (lead ? t`Team lead` : t`Subagent`),
    agent.model || t`model not stated`,
    agent.effort,
  ].filter(Boolean);
  return (
    <li data-agent={agent.name}>
      <span className="font-medium">{agent.name}</span>
      <span className="text-muted-foreground"> · {parts.join(" · ")}</span>
    </li>
  );
}

function TemplateArchiveButton({
  template,
  onArchive,
}: {
  template: TemplateDetail;
  onArchive: () => void;
}) {
  const { t } = useLingui();
  const actions = useTemplateActions();
  const [error, setError] = useState("");
  if (!template.archived_at) {
    return (
      <Button variant="outline" onClick={onArchive}>
        <Trans>Archive</Trans>
      </Button>
    );
  }
  return (
    <>
      <Button
        variant="outline"
        onClick={() =>
          void actions
            .restore(template.slug)
            .catch((refusal) => setError(reason(refusal) || t`Could not bring it back. Try again.`))
        }
      >
        <Trans>Bring back</Trans>
      </Button>
      {error && (
        <p role="alert" className="basis-full text-sm text-destructive">
          {error}
        </p>
      )}
    </>
  );
}

function ArchiveDialog({ template, onClose }: { template: TemplateDetail; onClose: () => void }) {
  const { t } = useLingui();
  const actions = useTemplateActions();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  return (
    <Dialog open onOpenChange={(next) => !next && !pending && onClose()}>
      <DialogContent role="alertdialog" showCloseButton={false} className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>
            <Trans>Archive {template.name}?</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              {template.name} leaves the list of templates to hire. Teams hired from it keep
              working. Trees that pin one of its versions keep hiring that version. You can bring it
              back.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <DialogClose render={<Button variant="outline" disabled={pending} />}>
            <Trans>Cancel</Trans>
          </DialogClose>
          <Button
            variant="destructive"
            disabled={pending}
            onClick={async () => {
              setPending(true);
              setError("");
              try {
                await actions.archive(template.slug);
                onClose();
              } catch (refusal) {
                setError(reason(refusal) || t`Could not archive it. Try again.`);
              } finally {
                setPending(false);
              }
            }}
          >
            <Trans>Archive {template.name}</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function ExportDialog({ template, onClose }: { template: TemplateDetail; onClose: () => void }) {
  const { t } = useLingui();
  const actions = useTemplateActions();
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const referred = template.version.children;
  return (
    <Dialog open onOpenChange={(next) => !next && onClose()}>
      <DialogContent showCloseButton={false} className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>
            <Trans>Export {template.name}</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              The file holds {template.name} at version {template.current_version}
            </Trans>
            {referred.length > 0 && (
              <>
                {" "}
                <Trans>
                  and every template it refers to:{" "}
                  {referred.map((child) => `${child.template} ${child.version}`).join(", ")}
                </Trans>
              </>
            )}
            {". "}
            <Trans>
              It holds their rules and agents. It never holds secrets, accounts, members or memory.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <DialogClose render={<Button variant="outline" />}>
            <Trans>Cancel</Trans>
          </DialogClose>
          <Button
            disabled={pending}
            onClick={async () => {
              setPending(true);
              setError("");
              try {
                const { file_name, file } = await actions.exportFile(template.slug);
                const link = document.createElement("a");
                link.href = URL.createObjectURL(
                  new Blob([JSON.stringify(file, null, 2)], { type: "application/json" }),
                );
                link.download = file_name;
                link.click();
                URL.revokeObjectURL(link.href);
                onClose();
              } catch (refusal) {
                setError(reason(refusal) || t`Could not export it. Try again.`);
              } finally {
                setPending(false);
              }
            }}
          >
            <Download aria-hidden />
            <Trans>Export</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function TemplateLink({ slug, children }: { slug: string; children: React.ReactNode }) {
  return (
    <Link
      to="/settings/templates"
      search={{ template: slug }}
      className="text-link underline-offset-4 hover:underline"
    >
      {children}
    </Link>
  );
}
