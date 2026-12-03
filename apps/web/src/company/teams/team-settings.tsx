import type { components } from "@gremlet/api-client";
import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { Input } from "@gremlet/ui/components/input";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { useMembers } from "../../issue-view/queries";
import { LastMove, MoveBanner, MoveButton } from "../../relocation/move-entry";
import { AccessBlock } from "../access/access-block";
import { type Team, useProject, useTeam, useUpdateTeam } from "../queries";
import { TeamStaffing } from "../staffing/team-staffing";
import { SaveTeamAsTemplate } from "../templates/save-team";
import { type AppliedDefault, useTemplate } from "../templates/template-api";
import { DefaultLine } from "../templates/template-preview";
import { useWorkers } from "../workspace/queries";
import { TeamPolicy } from "../workspace/team-policy";
import { CompactionBlock } from "./compaction-block";
import {
  accessLabels,
  accessOptions,
  controlClass,
  Field,
  harnessLabels,
  listItems,
  RepositoryAccessFields,
  repositoryRows,
} from "./fields";
import { useCanAddTeam } from "./hire-dialog";
import { ArchiveTeamDialog, ReportsToDialog } from "./team-line-dialogs";

type SettingsInput = Omit<components["schemas"]["TeamUpdateInput"], "team_id">;
const harnesses = ["claude_code", "codex", "oh_my_pi"] as const;

function settingsFields(team: Team) {
  return {
    name: team.name,
    purpose: team.purpose,
    harness: team.harness,
    pin: team.harness_version_pin ?? "",
    disciplines: team.disciplines.join(", "),
    instructions: team.instructions,
    repoAccess: team.repo_access,
    repositories: JSON.stringify(team.repositories ?? {}),
    target: team.target_worker_id ? "worker" : team.target_pool ? "pool" : "default",
    worker: team.target_worker_id ?? "",
    pool: team.target_pool ?? "",
    responsible: team.responsible_member_id,
    visibility: team.visibility,
    settings: JSON.stringify(team.settings ?? {}, null, 2),
    grants: team.grants.map(({ capability }) => capability).join("\n"),
  };
}

type TeamSettingsProps = {
  team: Team;
  projectVisibility?: Team["visibility"];
};

/// What a team took from the template version it was hired from, and whether it still holds it.
function TemplateOrigin({ team }: { team: Team }) {
  const { t, i18n } = useLingui();
  const origin = team.template;
  const pinned = useTemplate(origin?.template ?? "", origin?.version);
  if (!origin) return null;
  const node = pinned.data?.version.node;
  const applied =
    (team.settings as { defaults_applied?: AppliedDefault[] } | null)?.defaults_applied ?? [];
  const capabilities = (grants: NonNullable<typeof node>["grants"]) =>
    (grants ?? [])
      .map(({ capability }) => capability)
      .sort()
      .join(", ");
  const marks = node
    ? [
        {
          field: "harness",
          label: t`Harness`,
          value: i18n._(harnessLabels[node.harness]),
          same: node.harness === team.harness,
        },
        ...(node.harness_version_pin
          ? [
              {
                field: "harness_version_pin",
                label: t`Harness version pin`,
                value: node.harness_version_pin,
                same: node.harness_version_pin === team.harness_version_pin,
              },
            ]
          : []),
        ...(node.repo_access
          ? [
              {
                field: "repo_access",
                label: t`Repository access`,
                value: i18n._(accessLabels[node.repo_access]),
                same: node.repo_access === team.repo_access,
              },
            ]
          : []),
        ...(node.target_pool
          ? [
              {
                field: "target_pool",
                label: t`Where it runs`,
                value: node.target_pool,
                same: node.target_pool === team.target_pool,
              },
            ]
          : []),
        ...(node.disciplines && node.disciplines.length > 0
          ? [
              {
                field: "disciplines",
                label: t`Disciplines`,
                value: node.disciplines.join(", "),
                same: node.disciplines.join(", ") === team.disciplines.join(", "),
              },
            ]
          : []),
        ...(node.grants && node.grants.length > 0
          ? [
              {
                field: "grants",
                label: t`Capability grants`,
                value: capabilities(node.grants),
                same: capabilities(node.grants) === capabilities(team.grants),
              },
            ]
          : []),
      ]
    : [];
  return (
    <Card className="py-4" data-template-origin={origin.template}>
      <CardContent className="grid gap-3">
        <h2 className="text-base font-semibold">
          <Trans>From the template</Trans>
        </h2>
        <p className="text-sm text-muted-foreground">
          <Trans>
            Hired from {origin.template} v{origin.version}. A later version of the template does not
            change this team.
          </Trans>
        </p>
        {pinned.isPending ? (
          <Skeleton className="h-16 w-full" />
        ) : pinned.isError ? (
          <p role="alert" className="text-sm text-destructive">
            <Trans>Couldn’t read the template version this team came from.</Trans>
          </p>
        ) : (
          <ul className="grid gap-1.5 text-sm" aria-label={t`What the template set`}>
            {marks.map((mark) => (
              <li
                key={mark.field}
                data-from-template={mark.field}
                className="flex flex-wrap items-center gap-2"
              >
                <span className="text-muted-foreground">{mark.label}</span>
                <span className="font-medium">{mark.value}</span>
                <Badge variant={mark.same ? "secondary" : "outline"}>
                  {mark.same ? <Trans>From the template</Trans> : <Trans>Changed since</Trans>}
                </Badge>
              </li>
            ))}
          </ul>
        )}
        {applied.length > 0 && (
          <>
            <h3 className="text-sm font-medium">
              <Trans>Gremlet filled in</Trans>
            </h3>
            <p className="text-sm text-muted-foreground">
              <Trans>
                The template did not state these, so the platform set them for this team.
              </Trans>
            </p>
            <ul
              className="grid gap-1 text-sm text-muted-foreground"
              aria-label={t`Defaults applied`}
            >
              {applied.map((entry) => (
                <DefaultLine key={entry.field} entry={entry} team={team.name} />
              ))}
            </ul>
          </>
        )}
      </CardContent>
    </Card>
  );
}

export function TeamSettings(props: TeamSettingsProps) {
  return (
    <div className="grid gap-5">
      <TemplateOrigin team={props.team} />
      <TeamStaffing team={props.team} />
      <TeamPolicy key={props.team.id} team={props.team} />
      <Card className="py-4">
        <CardContent className="grid gap-3">
          <h2 className="text-base font-semibold">
            <Trans>Worker</Trans>
          </h2>
          <MoveBanner team={props.team} />
          <div className="flex flex-wrap items-center gap-3">
            <MoveButton team={props.team} />
            <LastMove teamId={props.team.id} />
          </div>
        </CardContent>
      </Card>
      <TeamSettingsForm {...props} />
      <AccessBlock
        target={{ kind: "team", id: props.team.id }}
        visibility={props.team.visibility}
        what="team"
      />
      <CompactionBlock team={props.team} />
      <SaveBlock team={props.team} />
      <ArchiveBlock team={props.team} />
    </div>
  );
}

export function TeamSettingsForm({ team, projectVisibility }: TeamSettingsProps) {
  const { t, i18n } = useLingui();
  const update = useUpdateTeam(team.id);
  const current = settingsFields(team);
  const [draft, setDraft] = useState<Partial<typeof current>>({});
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  const dirty = Object.keys(draft).length > 0;
  const form = { ...current, ...draft };
  const readOnly = Boolean(team.archived_at || team.dismissed_at);
  const memberList = useMembers();
  const members = memberList.data ?? [];
  const project = useProject(team.project_id);
  const repositories = project.data?.repositories ?? [];
  const workers = (useWorkers().data ?? []).filter(
    (worker) => !worker.revoked_at || worker.id === form.worker,
  );
  const pools = [
    ...new Set([...workers.flatMap((worker) => (worker.pool ? [worker.pool] : [])), form.pool]),
  ]
    .filter(Boolean)
    .sort();

  function change<K extends keyof typeof current>(key: K, value: (typeof current)[K]) {
    const next = { ...draft, [key]: value };
    if (value === current[key]) delete next[key];
    setDraft(next);
    setError("");
    setSaved(false);
  }

  async function save() {
    setError("");
    const input: SettingsInput = {};
    if (draft.name !== undefined) input.name = form.name.trim();
    if (draft.purpose !== undefined) input.purpose = form.purpose.trim();
    if (draft.harness !== undefined) input.harness = form.harness;
    if (draft.pin !== undefined) input.harness_version_pin = form.pin.trim() || null;
    if (draft.instructions !== undefined) input.instructions = form.instructions.trim();
    if (draft.repoAccess !== undefined) input.repo_access = form.repoAccess;
    if (draft.repositories !== undefined) input.repositories = repositoryRows(form.repositories);
    if (draft.visibility !== undefined) input.visibility = form.visibility;
    if (draft.responsible !== undefined) input.responsible_member_id = form.responsible.trim();
    if (draft.target !== undefined || draft.worker !== undefined || draft.pool !== undefined) {
      input.target_worker_id = form.target === "worker" ? form.worker.trim() : null;
      input.target_pool = form.target === "pool" ? form.pool.trim() : null;
    }
    if (draft.disciplines !== undefined) {
      const disciplines = listItems(form.disciplines);
      if (
        disciplines.length > 20 ||
        !disciplines.every((tag) => tag.length <= 60 && /^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(tag))
      ) {
        setError(
          t`Enter up to 20 disciplines using lowercase letters, digits, and single hyphens.`,
        );
        return;
      }
      input.disciplines = disciplines;
    }
    if (draft.grants !== undefined) {
      const lines = form.grants
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean);
      if (lines.some((line) => line.includes(":"))) {
        setError(
          t`A grant is limited by its capability group alone, so it takes no scope. Enter one capability per line.`,
        );
        return;
      }
      input.grants = lines.map((capability) => ({ capability, scope: "" }));
    }
    if (draft.settings !== undefined) {
      try {
        const value: unknown = JSON.parse(form.settings);
        if (
          value === null ||
          typeof value !== "object" ||
          Array.isArray(value) ||
          new TextEncoder().encode(JSON.stringify(value)).length > 16 * 1024
        ) {
          throw new Error();
        }
        input.settings = value;
      } catch {
        setError(t`Enter a JSON object of at most 16 KiB for additional settings.`);
        return;
      }
    }
    try {
      await update.mutateAsync(input);
      setDraft({});
      setSaved(true);
    } catch {
      setError(t`Couldn’t save these settings. Check the fields and try again.`);
    }
  }

  return (
    <Card className="py-4">
      <CardContent>
        <form
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <h2 className="mb-4 text-base font-semibold">
            <Trans>Team settings</Trans>
          </h2>
          <fieldset className="grid gap-4" disabled={readOnly || update.isPending}>
            <Field id="team-name" label={<Trans>Team name</Trans>}>
              <Input
                id="team-name"
                value={form.name}
                maxLength={200}
                required
                onChange={(event) => change("name", event.target.value)}
              />
            </Field>
            <Field id="team-purpose" label={<Trans>Purpose</Trans>}>
              <textarea
                id="team-purpose"
                rows={2}
                maxLength={2000}
                className={controlClass}
                value={form.purpose}
                onChange={(event) => change("purpose", event.target.value)}
              />
            </Field>
            <Field
              id="team-disciplines"
              label={<Trans>Disciplines</Trans>}
              hint={
                <Trans>
                  Separate tags with commas. Rules can be addressed to these disciplines across the
                  whole team.
                </Trans>
              }
            >
              <Input
                id="team-disciplines"
                aria-describedby="team-disciplines-hint"
                value={form.disciplines}
                onChange={(event) => change("disciplines", event.target.value)}
              />
            </Field>
            <Field id="team-instructions" label={<Trans>Team instructions</Trans>}>
              <textarea
                id="team-instructions"
                rows={4}
                maxLength={50000}
                className={controlClass}
                value={form.instructions}
                onChange={(event) => change("instructions", event.target.value)}
              />
            </Field>
            <div className="grid gap-4 sm:grid-cols-2">
              <Field id="team-harness" label={<Trans>Harness</Trans>}>
                <select
                  id="team-harness"
                  className={controlClass}
                  value={form.harness}
                  onChange={(event) => change("harness", event.target.value as Team["harness"])}
                >
                  {harnesses.map((value) => (
                    <option key={value} value={value}>
                      {i18n._(harnessLabels[value])}
                    </option>
                  ))}
                </select>
              </Field>
              <Field id="team-pin" label={<Trans>Harness version pin</Trans>}>
                <Input
                  id="team-pin"
                  value={form.pin}
                  maxLength={100}
                  placeholder={t`Worker’s installed version`}
                  onChange={(event) => change("pin", event.target.value)}
                />
              </Field>
              <Field id="team-access" label={<Trans>Repository access</Trans>}>
                <select
                  id="team-access"
                  className={controlClass}
                  value={form.repoAccess}
                  onChange={(event) =>
                    change("repoAccess", event.target.value as Team["repo_access"])
                  }
                >
                  {accessOptions.map((value) => (
                    <option key={value} value={value}>
                      {i18n._(accessLabels[value])}
                    </option>
                  ))}
                </select>
              </Field>
              <Field id="team-visibility" label={<Trans>Visibility</Trans>}>
                <select
                  id="team-visibility"
                  className={controlClass}
                  value={form.visibility}
                  onChange={(event) =>
                    change("visibility", event.target.value as Team["visibility"])
                  }
                >
                  <option
                    value="organization"
                    disabled={projectVisibility === "private"}
                  >{t`Organization`}</option>
                  <option value="private">{t`Private`}</option>
                </select>
              </Field>
              <Field id="team-target" label={<Trans>Run target</Trans>}>
                <select
                  id="team-target"
                  className={controlClass}
                  value={form.target}
                  onChange={(event) => change("target", event.target.value)}
                >
                  <option value="default">{t`Project default pool`}</option>
                  <option value="pool">{t`Worker pool`}</option>
                  <option value="worker">{t`Specific worker`}</option>
                </select>
              </Field>
              {form.target === "worker" && (
                <Field id="team-worker" label={<Trans>Worker</Trans>}>
                  <select
                    id="team-worker"
                    required
                    className={controlClass}
                    value={form.worker}
                    onChange={(event) => change("worker", event.target.value)}
                  >
                    <option value="" disabled>
                      {t`Choose a worker`}
                    </option>
                    {workers.map((worker) => (
                      <option key={worker.id} value={worker.id}>
                        {worker.name === worker.hostname
                          ? worker.name
                          : t`${worker.name} (${worker.hostname})`}
                      </option>
                    ))}
                  </select>
                </Field>
              )}
              {form.target === "pool" && (
                <Field id="team-pool" label={<Trans>Worker pool</Trans>}>
                  <select
                    id="team-pool"
                    required
                    className={controlClass}
                    value={form.pool}
                    onChange={(event) => change("pool", event.target.value)}
                  >
                    <option value="" disabled>
                      {pools.length ? t`Choose a pool` : t`No worker is in a pool yet`}
                    </option>
                    {pools.map((pool) => (
                      <option key={pool} value={pool}>
                        {pool}
                      </option>
                    ))}
                  </select>
                </Field>
              )}
            </div>
            <Field
              id="team-responsible"
              label={<Trans>Responsible member</Trans>}
              hint={
                <Trans>
                  Runs use their worker’s credentials. This member’s budget and permissions apply to
                  the team’s runs unless an issue has another responsible member, and they answer
                  the team’s asks and approvals by default.
                </Trans>
              }
            >
              <select
                id="team-responsible"
                required
                className={controlClass}
                aria-describedby="team-responsible-hint"
                value={form.responsible}
                onChange={(event) => change("responsible", event.target.value)}
              >
                {!members.some((member) => member.id === form.responsible) && (
                  <option value={form.responsible}>
                    {memberList.isPending ? t`Loading…` : t`A former member`}
                  </option>
                )}
                {members.map((member) => (
                  <option key={member.id} value={member.id}>
                    {member.name}
                  </option>
                ))}
              </select>
            </Field>
            <RepositoryAccessFields
              id="team-repositories"
              value={form.repositories}
              repositories={repositories}
              disabled={readOnly || update.isPending}
              onChange={(next) => change("repositories", next)}
            />
            <div className="grid gap-1">
              <p className="font-medium">
                <Trans>Reports to</Trans>
              </p>
              <ReportsTo team={team} readOnly={readOnly} />
            </div>
            <details className="rounded-lg border">
              <summary className="cursor-pointer rounded-lg px-3 py-2 font-medium">
                <Trans>Advanced settings</Trans>
              </summary>
              <div className="grid gap-4 border-t p-3">
                <ScopedGrants team={team} disabled={readOnly || update.isPending} />
                <Field id="team-grants" label={<Trans>Capability grants</Trans>}>
                  <textarea
                    id="team-grants"
                    rows={3}
                    className={`${controlClass} font-mono`}
                    value={form.grants}
                    onChange={(event) => change("grants", event.target.value)}
                  />
                </Field>
                <Field
                  id="team-settings-json"
                  label={<Trans>Additional settings</Trans>}
                  hint={<Trans>A JSON object. Saving replaces all additional settings.</Trans>}
                >
                  <textarea
                    id="team-settings-json"
                    aria-describedby="team-settings-json-hint"
                    rows={4}
                    className={`${controlClass} font-mono`}
                    value={form.settings}
                    onChange={(event) => change("settings", event.target.value)}
                  />
                </Field>
              </div>
            </details>
          </fieldset>
          {!readOnly && (
            <div className="mt-5 grid gap-3 border-t pt-4">
              <p className="text-xs text-muted-foreground">
                <Trans>Changes apply from the team’s next run.</Trans>
              </p>
              {error && (
                <p role="alert" className="text-destructive">
                  {error}
                </p>
              )}
              {saved && (
                <p role="status">
                  <Trans>Settings saved.</Trans>
                </p>
              )}
              <div className="flex flex-wrap items-center gap-2">
                <Button type="submit" disabled={!dirty || !form.name.trim() || update.isPending}>
                  <Trans>Save settings</Trans>
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  disabled={!dirty || update.isPending}
                  onClick={() => {
                    setDraft({});
                    setError("");
                    setSaved(false);
                  }}
                >
                  <Trans>Discard</Trans>
                </Button>
              </div>
            </div>
          )}
        </form>
      </CardContent>
    </Card>
  );
}

function ReportsTo({ team, readOnly }: { team: Team; readOnly: boolean }) {
  const canManage = useCanAddTeam();
  const members = useMembers().data ?? [];
  const [open, setOpen] = useState(false);
  const person = team.reports_to_member_id ?? team.responsible_member_id;
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1" data-reports-to>
      {team.parent_team_id ? (
        <ParentTeamLink id={team.parent_team_id} />
      ) : (
        <span>
          {members.find((member) => member.id === person)?.name ?? <Trans>A member</Trans>}
        </span>
      )}
      {canManage && !readOnly && (
        <Button type="button" variant="outline" size="sm" onClick={() => setOpen(true)}>
          <Trans>Change</Trans>
        </Button>
      )}
      <Link
        to="/projects/$projectId"
        params={{ projectId: team.project_id }}
        className="text-sm text-link underline-offset-4 hover:underline"
      >
        <Trans>See it in the tree</Trans>
      </Link>
      {open && <ReportsToDialog team={team} open onOpenChange={setOpen} />}
    </div>
  );
}

function SaveBlock({ team }: { team: Team }) {
  const canManage = useCanAddTeam();
  if (!canManage || team.archived_at || team.dismissed_at) return null;
  return <SaveTeamAsTemplate team={team} />;
}

function ArchiveBlock({ team }: { team: Team }) {
  const canManage = useCanAddTeam();
  const [open, setOpen] = useState(false);
  if (!canManage || team.archived_at || team.dismissed_at) return null;
  return (
    <Card>
      <CardContent className="grid gap-3">
        <h3 className="font-medium">
          <Trans>Archive</Trans>
        </h3>
        <p className="text-sm text-muted-foreground">
          <Trans>
            An archived team takes no new work and leaves the sidebar and the tree. Its issues,
            conversations and sessions stay readable.
          </Trans>
        </p>
        <Button variant="destructive" className="w-fit" onClick={() => setOpen(true)}>
          <Trans>Archive {team.name}</Trans>
        </Button>
        {open && <ArchiveTeamDialog team={team} open onOpenChange={setOpen} />}
      </CardContent>
    </Card>
  );
}

/// Grants an earlier version stored with a scope, shown as they are: a scope
/// limits nothing, so the panel says so and clears them in one action.
function ScopedGrants({ team, disabled }: { team: Team; disabled: boolean }) {
  const update = useUpdateTeam(team.id);
  const scoped = team.grants.filter((grant) => grant.scope);
  if (scoped.length === 0) return null;
  return (
    <div className="grid gap-2 rounded-lg border border-dashed p-3 text-sm">
      <p>
        <Trans>
          These grants were saved with a scope. A grant is limited by its capability group alone, so
          each of them applies in full.
        </Trans>
      </p>
      <ul className="grid gap-1 font-mono text-xs">
        {scoped.map((grant) => (
          <li key={grant.capability}>
            {grant.capability} — {grant.scope}
          </li>
        ))}
      </ul>
      <Button
        type="button"
        variant="outline"
        className="w-fit"
        disabled={disabled || update.isPending}
        onClick={() =>
          update.mutate({
            grants: team.grants.map(({ capability }) => ({ capability, scope: "" })),
          })
        }
      >
        <Trans>Save them without their scopes</Trans>
      </Button>
    </div>
  );
}

function ParentTeamLink({ id }: { id: string }) {
  const parent = useTeam(id);
  const { t } = useLingui();
  return (
    <Link
      to="/teams/$teamId"
      params={{ teamId: id }}
      className="w-fit text-primary underline underline-offset-4"
    >
      {parent.data?.name || t`Parent team`}
    </Link>
  );
}
