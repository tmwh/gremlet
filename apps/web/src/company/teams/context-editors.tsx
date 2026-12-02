import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { useId, useState } from "react";
import { useMembers } from "../../issue-view/queries";
import type { Team } from "../queries";
import {
  type LoadMode,
  type MemoryEntry,
  type Rule,
  type RuleVersion,
  type Selector,
  useContextWrite,
  useEffectiveContext,
  useMemoryEntry,
  useVersions,
} from "./context-queries";
import { controlClass, Field, listItems } from "./fields";
import { loadModes, useAgentName } from "./team-context";

const areaClass = `${controlClass} min-h-32 resize-y font-mono text-xs leading-5 max-[760px]:text-base`;
const keyPattern = /^[a-z0-9]+(-[a-z0-9]+)*$/;

export function RuleEditor({
  team,
  projectId,
  rule,
  initialKey,
  readOnly,
  memberName,
  onClose,
}: {
  team?: Team;
  projectId?: string;
  rule?: Rule;
  initialKey?: string;
  readOnly: boolean;
  memberName: (id?: string | null) => string;
  onClose: () => void;
}) {
  const { t, i18n } = useLingui();
  const id = useId();
  const current = rule?.version;
  const selector = (current?.selector ?? {}) as Selector;
  const [key, setKey] = useState(rule?.key ?? initialKey ?? "");
  const [description, setDescription] = useState(current?.description ?? "");
  const [mode, setMode] = useState<LoadMode>(current?.load_mode ?? "always");
  const [disciplines, setDisciplines] = useState((selector.disciplines ?? []).join(", "));
  const [roles, setRoles] = useState((selector.roles ?? []).join(", "));
  const [labels, setLabels] = useState((selector.labels ?? []).join(", "));
  const [body, setBody] = useState(current?.body ?? "");
  const scope = team?.id ?? (projectId ? `project:${projectId}` : "organization");
  const effective = useEffectiveContext(team?.id, []);
  const agentName = useAgentName(team);
  const save = useContextWrite(scope, ({ client, header }) =>
    client.POST("/v1/rules", {
      params: { header },
      body: {
        owner_type: team ? "team" : projectId ? "project" : "organization",
        team_id: team?.id,
        project_id: team ? undefined : projectId,
        key,
        description: description.trim(),
        load_mode: mode,
        selector: Object.fromEntries(
          Object.entries({
            disciplines: listItems(disciplines),
            roles: listItems(roles),
            labels: listItems(labels),
          }).filter(([, values]) => values.length > 0),
        ),
        body,
        enabled: true,
      },
    }),
  );
  const archive = useContextWrite(scope, ({ client, header }) =>
    client.POST("/v1/rules/{rule_id}/archive", {
      params: { header, path: { rule_id: rule?.id ?? "" } },
      body: {},
    }),
  );
  const pending = save.isPending || archive.isPending;
  const error = save.error ?? archive.error;
  const valid =
    keyPattern.test(key) &&
    key.length <= 60 &&
    description.trim().length > 0 &&
    body.trim().length > 0 &&
    (mode !== "trigger" || listItems(labels).length > 0);

  const wanted = { disciplines: listItems(disciplines), roles: listItems(roles) };
  const agents = effective.data?.agents ?? [];
  const reached = agents.filter(
    (agent) =>
      (wanted.disciplines.length === 0 ||
        wanted.disciplines.some((tag) => agent.disciplines.includes(tag))) &&
      (wanted.roles.length === 0 || wanted.roles.includes(agent.handle)),
  );
  const missed = agents.filter((agent) => !reached.includes(agent));
  const reachedNames = reached.map((agent) => agentName(agent.handle)).join(", ");
  const missedNames = missed.map((agent) => agentName(agent.handle)).join(", ");
  const modes: [LoadMode, string][] = [
    ["always", t`Short text in the system text of every run`],
    ["index", t`The agent sees the description and opens the text when it is relevant`],
    ["trigger", t`Delivered when the agent picks up an issue with a matching label`],
  ];

  return (
    <Dialog open onOpenChange={(open) => !open && !pending && onClose()}>
      <DialogContent className="max-h-[90dvh] overflow-y-auto sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>{rule ? t`Edit rule` : t`New rule`}</DialogTitle>
          <DialogDescription>
            {team ? (
              <Trans>Owned by {team.name}.</Trans>
            ) : projectId ? (
              <Trans>Owned by this project.</Trans>
            ) : (
              <Trans>Owned by the organization.</Trans>
            )}
          </DialogDescription>
        </DialogHeader>
        <form
          id={`${id}-form`}
          className="grid gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            if (valid) save.mutate(undefined, { onSuccess: onClose });
          }}
        >
          <Field
            id={`${id}-key`}
            label={t`Key`}
            hint={
              team
                ? t`A rule with the same key as a broader one replaces it for this team.`
                : t`A team or a project can replace this rule with one of the same key.`
            }
          >
            <input
              id={`${id}-key`}
              value={key}
              disabled={Boolean(rule) || readOnly}
              onChange={(event) => setKey(event.target.value.trim().toLowerCase())}
              className={`${controlClass} font-mono`}
              aria-describedby={`${id}-key-hint`}
            />
          </Field>
          <Field id={`${id}-description`} label={t`Description`}>
            <input
              id={`${id}-description`}
              value={description}
              maxLength={200}
              disabled={readOnly}
              onChange={(event) => setDescription(event.target.value)}
              className={controlClass}
            />
          </Field>
          <fieldset className="grid gap-2">
            <legend className="mb-2 text-sm font-medium">
              <Trans>Load</Trans>
            </legend>
            {modes.map(([value, hint]) => (
              <label
                key={value}
                className="flex cursor-pointer items-start gap-2 rounded-lg border p-2.5 has-checked:border-primary has-checked:bg-accent/40"
              >
                <input
                  type="radio"
                  name={`${id}-mode`}
                  value={value}
                  checked={mode === value}
                  disabled={readOnly}
                  onChange={() => setMode(value)}
                  className="mt-1"
                />
                <span className="grid">
                  <span className="text-sm font-medium">{i18n._(loadModes[value])}</span>
                  <span className="text-xs text-muted-foreground">{hint}</span>
                </span>
              </label>
            ))}
          </fieldset>
          <fieldset className="grid gap-3">
            <legend className="mb-1 text-sm font-medium">
              <Trans>Who it is for</Trans>
            </legend>
            <Field id={`${id}-disciplines`} label={t`Disciplines`}>
              <input
                id={`${id}-disciplines`}
                value={disciplines}
                placeholder="engineering"
                disabled={readOnly}
                onChange={(event) => setDisciplines(event.target.value)}
                className={controlClass}
              />
            </Field>
            <Field id={`${id}-roles`} label={t`Roles`}>
              <input
                id={`${id}-roles`}
                value={roles}
                placeholder="lead"
                disabled={readOnly}
                onChange={(event) => setRoles(event.target.value)}
                className={controlClass}
              />
            </Field>
            <Field
              id={`${id}-labels`}
              label={t`Labels`}
              hint={t`Within a line any value matches; every line that is filled in must match. An empty line matches everyone.`}
            >
              <input
                id={`${id}-labels`}
                value={labels}
                placeholder={mode === "trigger" ? "bug" : ""}
                disabled={readOnly}
                onChange={(event) => setLabels(event.target.value)}
                className={controlClass}
                aria-describedby={`${id}-labels-hint`}
              />
            </Field>
          </fieldset>
          <Field id={`${id}-body`} label={t`Text`}>
            <textarea
              id={`${id}-body`}
              value={body}
              disabled={readOnly}
              onChange={(event) => setBody(event.target.value)}
              className={areaClass}
            />
          </Field>
          {team && (
            <div className="grid gap-1">
              <span className="text-sm font-medium">
                <Trans>Who gets this</Trans>
              </span>
              <p className="text-sm text-muted-foreground" data-testid="who-gets-this">
                {reached.length === 0 ? (
                  <Trans>Nobody in {team.name}.</Trans>
                ) : (
                  <Trans>
                    {reachedNames} · {reached.length} of {agents.length} agents in {team.name}.
                  </Trans>
                )}{" "}
                {missed.length > 0 && <Trans>Not {missedNames}.</Trans>}
              </p>
            </div>
          )}
        </form>
        {rule && (
          <Versions
            scope={scope}
            teamId={team?.id}
            rule={rule}
            readOnly={readOnly}
            author={(version) =>
              version.author_run_id ? t`the team` : memberName(version.author_member_id)
            }
          />
        )}
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error.message}
          </p>
        )}
        <DialogFooter className="items-center">
          <span className="text-xs text-muted-foreground sm:mr-auto">
            <Trans>Applies from the next run of each agent.</Trans>
          </span>
          {rule && !rule.archived_at && !readOnly && (
            <Button
              type="button"
              variant="outline"
              disabled={pending}
              onClick={() => archive.mutate(undefined, { onSuccess: onClose })}
            >
              <Trans>Archive</Trans>
            </Button>
          )}
          <Button type="button" variant="ghost" disabled={pending} onClick={onClose}>
            <Trans>Cancel</Trans>
          </Button>
          {!readOnly && (
            <Button type="submit" form={`${id}-form`} disabled={!valid || pending}>
              <Trans>Save rule</Trans>
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function Versions({
  scope,
  teamId,
  rule,
  readOnly,
  author,
}: {
  scope: string;
  teamId?: string;
  rule: Rule;
  readOnly: boolean;
  author: (version: RuleVersion) => string;
}) {
  const { t, i18n } = useLingui();
  const versions = useVersions(scope, rule);
  const memory = rule.kind === "memory";
  const restore = useContextWrite(scope, ({ client, header }, version: number) =>
    memory
      ? client.POST("/v1/memory/{key}/restore", {
          params: { header, path: { key: rule.key } },
          body: { team_id: teamId ?? "", version },
        })
      : client.POST("/v1/rules/{rule_id}/rollback", {
          params: { header, path: { rule_id: rule.id } },
          body: { version },
        }),
  );
  return (
    <section aria-label={t`Versions`} className="grid gap-2 border-t pt-3">
      <h3 className="text-sm font-medium">
        <Trans>Versions</Trans>
      </h3>
      <ul className="grid gap-1">
        {versions.map((query, index) => {
          const number = rule.current_version - index;
          const version = query.data;
          const latest = number === rule.current_version && !rule.archived_at;
          return (
            <li key={number} data-version={number} className="rounded-lg border p-2 text-sm">
              {!version ? (
                <Skeleton className="h-5 w-40" />
              ) : (
                <details>
                  <summary className="flex cursor-pointer flex-wrap items-center gap-2">
                    <span className="font-medium">v{number}</span>
                    {latest && (
                      <Badge variant="secondary">
                        <Trans>Current</Trans>
                      </Badge>
                    )}
                    {version.restored_from_version && (
                      <Badge variant="outline">
                        <Trans>Restored from v{version.restored_from_version}</Trans>
                      </Badge>
                    )}
                    <span className="text-xs text-muted-foreground">
                      {author(version)} ·{" "}
                      {i18n.date(new Date(version.created_at), {
                        dateStyle: "medium",
                        timeStyle: "short",
                      })}
                    </span>
                    {!latest && !readOnly && (
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        className="ml-auto"
                        disabled={restore.isPending}
                        onClick={(event) => {
                          event.preventDefault();
                          restore.mutate(number);
                        }}
                      >
                        {memory ? (
                          <Trans>Restore v{number}</Trans>
                        ) : (
                          <Trans>Roll back to v{number}</Trans>
                        )}
                      </Button>
                    )}
                  </summary>
                  <p className="mt-2 text-xs text-muted-foreground">{version.description}</p>
                  <pre className="mt-1 max-h-40 overflow-auto rounded bg-muted p-2 font-mono text-xs whitespace-pre-wrap wrap-anywhere">
                    {version.body}
                  </pre>
                </details>
              )}
            </li>
          );
        })}
      </ul>
      {restore.error && (
        <p role="alert" className="text-sm text-destructive">
          {restore.error.message}
        </p>
      )}
    </section>
  );
}

export function MemoryEditor({
  team,
  entry,
  readOnly,
  onClose,
}: {
  team: Team;
  entry?: MemoryEntry;
  readOnly: boolean;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const loaded = useMemoryEntry(team.id, entry?.key);
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-h-[90dvh] overflow-y-auto sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>{entry ? t`Memory entry` : t`New memory entry`}</DialogTitle>
          <DialogDescription>
            <Trans>The lead sees each entry’s description at the start of a run.</Trans>
          </DialogDescription>
        </DialogHeader>
        {entry && !loaded.data ? (
          loaded.isError ? (
            <p role="alert" className="text-sm">
              <Trans>Couldn’t load this entry.</Trans>
            </p>
          ) : (
            <Skeleton className="h-40 w-full" />
          )
        ) : (
          <MemoryForm
            key={loaded.data?.current_version ?? "new"}
            team={team}
            entry={loaded.data}
            pinned={entry?.pinned ?? false}
            readOnly={readOnly}
            onClose={onClose}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}

function MemoryForm({
  team,
  entry,
  pinned: wasPinned,
  readOnly,
  onClose,
}: {
  team: Team;
  entry?: Rule;
  pinned: boolean;
  readOnly: boolean;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const id = useId();
  const members = useMembers().data ?? [];
  const current = entry?.version;
  const [key, setKey] = useState(entry?.key ?? "");
  const [description, setDescription] = useState(current?.description ?? "");
  const [body, setBody] = useState(current?.body ?? "");
  const [pinned, setPinned] = useState(wasPinned);
  const save = useContextWrite(team.id, ({ client, header }) =>
    client.POST("/v1/memory/{key}", {
      params: { header, path: { key } },
      body: { team_id: team.id, description: description.trim(), body, pinned },
    }),
  );
  const remove = useContextWrite(team.id, ({ client, header }) =>
    client.POST("/v1/memory/{key}/delete", {
      params: { header, path: { key } },
      body: { team_id: team.id },
    }),
  );
  const pending = save.isPending || remove.isPending;
  const error = save.error ?? remove.error;
  const valid =
    keyPattern.test(key) &&
    key.length <= 60 &&
    description.trim().length > 0 &&
    body.trim().length > 0;
  const author = (version: RuleVersion) =>
    version.author_run_id
      ? t`the lead`
      : (members.find((member) => member.id === version.author_member_id)?.name ?? t`a member`);

  return (
    <>
      <form
        id={`${id}-form`}
        className="grid gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          if (valid) save.mutate(undefined, { onSuccess: onClose });
        }}
      >
        {current && (
          <p className="text-xs text-muted-foreground">
            <Trans>
              v{entry?.current_version} · written by {author(current)}
            </Trans>
          </p>
        )}
        <Field id={`${id}-key`} label={t`Key`}>
          <input
            id={`${id}-key`}
            value={key}
            disabled={Boolean(entry) || readOnly}
            onChange={(event) => setKey(event.target.value.trim().toLowerCase())}
            className={`${controlClass} font-mono`}
          />
        </Field>
        <Field
          id={`${id}-description`}
          label={t`Description`}
          hint={t`One line. This is all the lead sees until it opens the entry.`}
        >
          <input
            id={`${id}-description`}
            value={description}
            maxLength={200}
            disabled={readOnly}
            onChange={(event) => setDescription(event.target.value)}
            className={controlClass}
            aria-describedby={`${id}-description-hint`}
          />
        </Field>
        <Field id={`${id}-body`} label={t`Body`}>
          <textarea
            id={`${id}-body`}
            value={body}
            disabled={readOnly}
            onChange={(event) => setBody(event.target.value)}
            className={areaClass}
          />
        </Field>
        <label className="flex items-start gap-2 text-sm">
          <input
            type="checkbox"
            checked={pinned}
            disabled={readOnly}
            onChange={(event) => setPinned(event.target.checked)}
            className="mt-1"
          />
          <span className="grid">
            <span>
              <Trans>Always in the lead’s system text</Trans>
            </span>
            <span className="text-xs text-muted-foreground">
              <Trans>
                Only a person can switch this on. An entry an agent wrote stays index-only.
              </Trans>
            </span>
          </span>
        </label>
      </form>
      {entry && (
        <Versions
          scope={team.id}
          teamId={team.id}
          rule={entry}
          readOnly={readOnly}
          author={author}
        />
      )}
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error.message}
        </p>
      )}
      <DialogFooter className="items-center">
        <span className="text-xs text-muted-foreground sm:mr-auto">
          <Trans>The lead sees it from the next run.</Trans>
        </span>
        {entry && !entry.archived_at && !readOnly && (
          <Button
            type="button"
            variant="destructive"
            disabled={pending}
            onClick={() => remove.mutate(undefined, { onSuccess: onClose })}
          >
            <Trans>Delete</Trans>
          </Button>
        )}
        <Button type="button" variant="ghost" disabled={pending} onClick={onClose}>
          <Trans>Cancel</Trans>
        </Button>
        {!readOnly && (
          <Button type="submit" form={`${id}-form`} disabled={!valid || pending}>
            <Trans>Save</Trans>
          </Button>
        )}
      </DialogFooter>
    </>
  );
}
