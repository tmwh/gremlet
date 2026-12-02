import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@gremlet/ui/components/dialog";
import { Input } from "@gremlet/ui/components/input";
import { Trans, useLingui } from "@lingui/react/macro";

import { Plus } from "lucide-react";
import { type FormEvent, useId, useRef, useState } from "react";
import { sentence } from "../../issue-view/terminal-access";
import { useAllWorkerLogins } from "../../workers/login-queries";
import { type Team, useCompany, useCreateTeam, useProjects, useTeams } from "../queries";
import { ImportDialog } from "../templates/import-dialog";
import { useTemplates } from "../templates/template-api";
import { TemplateHire } from "../templates/template-hire";
import { TemplateMark } from "../templates/template-parts";
import { useWorkers } from "../workspace/queries";
import { accessLabels, accessOptions, controlClass, Field, harnessLabels } from "./fields";

const harnesses = ["claude_code", "codex", "oh_my_pi"] as const;
type Harness = (typeof harnesses)[number];

const modelExamples: Record<Harness, string> = {
  claude_code: "haiku",
  codex: "gpt-6-luna",
  oh_my_pi: "openai-codex/gpt-6-luna",
};

export const useCanAddTeam = () => {
  const { role } = useCompany();
  return role === "owner" || role === "admin";
};

type Step = "choose" | "blank" | "template";

// Hiring a team into a project: first what to hire (a blank team, one of the organization's
// templates, or a template file), then its setup. A blank team is created as its form says; a
// template is reviewed through its preview before anything is created. Opens from its own button,
// or, given open and onOpenChange, from wherever the caller puts it, such as a team's row with
// parent set so the new team reports to that team, or a template's page with template set.
export function HireDialog({
  projectId,
  parent,
  template,
  onCreated,
  open: shown,
  onOpenChange,
}: {
  projectId?: string;
  parent?: Team;
  template?: string;
  onCreated?: (team: Team) => void;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const { t, i18n } = useLingui();
  const id = useId();
  const nameInput = useRef<HTMLInputElement>(null);
  const submitting = useRef(false);
  const [ownOpen, setOwnOpen] = useState(false);
  const open = shown ?? ownOpen;
  const setOpen = onOpenChange ?? setOwnOpen;
  const [step, setStep] = useState<Step>("choose");
  const [choice, setChoice] = useState(template ?? "blank");
  const [importing, setImporting] = useState(false);
  const [project, setProject] = useState(projectId ?? "");
  const [reportsTo, setReportsTo] = useState(parent?.id ?? "");
  const [name, setName] = useState("");
  const [harness, setHarness] = useState<Harness>();
  const [error, setError] = useState("");
  const createTeam = useCreateTeam();
  const projects = useProjects();
  const templates = (useTemplates().data ?? []).filter((entry) => !entry.archived_at);
  const workers = useWorkers();
  const logins = useAllWorkerLogins();
  const pending = createTeam.isPending;

  const openProjects = (projects.data ?? []).filter((entry) => !entry.archived_at);
  const projectChosen = project || openProjects[0]?.id || "";
  const projectTeams = (useTeams(projectChosen || undefined).data ?? []).filter(
    (team) => team.project_id === projectChosen && !team.archived_at,
  );
  const parentTeam = parent ?? projectTeams.find((team) => team.id === reportsTo);
  const liveWorkers = (workers.data ?? []).filter((worker) => !worker.revoked_at);
  const chosen =
    harness ??
    harnesses.find((entry) =>
      liveWorkers.some((worker) => worker.harnesses.some((h) => h.harness === entry)),
    ) ??
    "claude_code";
  const piLogins = (logins.data ?? []).flatMap((login) => {
    const worker = liveWorkers.find((entry) => entry.id === login.worker_id);
    return login.harness === "oh_my_pi" && login.chosen && worker
      ? [{ id: login.id, provider: login.provider, workerName: worker.name }]
      : [];
  });
  const projectName = openProjects.find((entry) => entry.id === projectChosen)?.name ?? "";

  function reset() {
    setStep("choose");
    setChoice(template ?? "blank");
    setReportsTo(parent?.id ?? "");
    setName("");
    setHarness(undefined);
    setError("");
  }

  function hired(team: Team) {
    setOpen(false);
    reset();
    onCreated?.(team);
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitting.current) return;
    const form = new FormData(event.currentTarget);
    const text = (field: string) => String(form.get(field) ?? "").trim();
    submitting.current = true;
    setError("");
    try {
      hired(
        await createTeam.mutateAsync({
          project_id: projectChosen,
          ...(parentTeam && { parent_team_id: parentTeam.id }),
          name: name.trim(),
          purpose: text("purpose") || null,
          harness: chosen,
          repo_access: text("access") as (typeof accessOptions)[number],
          lead: {
            name: text("lead") || t`Lead`,
            model: text("model") || null,
            effort: text("effort") || null,
          },
        }),
      );
    } catch (refusal) {
      const reason = refusal instanceof Error ? refusal.message : "";
      setError(
        reason ? sentence(reason) : t`Could not hire the team. Check the details and try again.`,
      );
    } finally {
      submitting.current = false;
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (submitting.current) return;
        setOpen(next);
        if (!next) reset();
      }}
    >
      {shown === undefined && (
        <DialogTrigger render={<Button />}>
          <Plus aria-hidden />
          <Trans>Hire a team</Trans>
        </DialogTrigger>
      )}
      <DialogContent
        initialFocus={step === "blank" ? nameInput : undefined}
        showCloseButton={false}
        className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-2xl"
      >
        <DialogHeader>
          <DialogTitle>
            {projectName ? <Trans>Hire into {projectName}</Trans> : <Trans>Hire a team</Trans>}
          </DialogTitle>
          <DialogDescription>
            {parentTeam ? (
              <Trans>The new team reports to {parentTeam.name}.</Trans>
            ) : (
              <Trans>The new team reports to you.</Trans>
            )}
          </DialogDescription>
        </DialogHeader>
        {step === "choose" && (
          <form
            className="space-y-5"
            onSubmit={(event) => {
              event.preventDefault();
              setStep(choice === "blank" ? "blank" : "template");
            }}
          >
            <div className="grid gap-4 sm:grid-cols-2">
              {!projectId && (
                <Field id={`${id}-project`} label={<Trans>Project</Trans>}>
                  <select
                    id={`${id}-project`}
                    value={projectChosen}
                    onChange={(event) => {
                      setProject(event.target.value);
                      setReportsTo("");
                    }}
                    className={controlClass}
                  >
                    {openProjects.map((entry) => (
                      <option key={entry.id} value={entry.id}>
                        {entry.name}
                      </option>
                    ))}
                  </select>
                </Field>
              )}
              {!parent && (
                <Field id={`${id}-reports`} label={<Trans>Reports to</Trans>}>
                  <select
                    id={`${id}-reports`}
                    value={reportsTo}
                    onChange={(event) => setReportsTo(event.target.value)}
                    className={controlClass}
                  >
                    <option value="">{t`Nobody above it: it reports to you`}</option>
                    {projectTeams.map((team) => (
                      <option key={team.id} value={team.id}>
                        {team.name}
                      </option>
                    ))}
                  </select>
                </Field>
              )}
            </div>
            <fieldset className="space-y-2">
              <legend className="mb-2 text-sm font-medium">
                <Trans>What to hire</Trans>
              </legend>
              <div className="grid gap-2" role="radiogroup">
                <Choice
                  name={`${id}-choice`}
                  value="blank"
                  checked={choice === "blank"}
                  onChange={setChoice}
                  title={t`Blank team`}
                  detail={t`No template. You name the team, choose its harness and name its lead. Add subagents in its roster afterwards.`}
                />
                {templates.map((entry) => (
                  <Choice
                    key={entry.slug}
                    name={`${id}-choice`}
                    value={entry.slug}
                    checked={choice === entry.slug}
                    onChange={setChoice}
                    title={entry.name}
                    detail={entry.description}
                    mark={<TemplateMark template={entry} />}
                  />
                ))}
              </div>
              <Button type="button" variant="outline" size="sm" onClick={() => setImporting(true)}>
                <Trans>From a file</Trans>
              </Button>
            </fieldset>
            {choice === "blank" && (
              <p className="rounded-lg bg-muted/50 px-3 py-2 text-sm" data-this-hires>
                <Trans>
                  This hires one team with one agent, its lead. Nothing else is created.
                </Trans>
              </p>
            )}
            <DialogFooter>
              <DialogClose render={<Button variant="outline" />}>
                <Trans>Cancel</Trans>
              </DialogClose>
              <Button type="submit" disabled={!projectChosen}>
                <Trans>Continue</Trans>
              </Button>
            </DialogFooter>
          </form>
        )}
        {step === "blank" && (
          <form onSubmit={submit} className="space-y-5" aria-busy={pending}>
            <fieldset disabled={pending} className="min-w-0 space-y-4">
              <Field id={`${id}-name`} label={<Trans>Team name</Trans>}>
                <Input
                  ref={nameInput}
                  id={`${id}-name`}
                  name="name"
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  required
                  maxLength={200}
                  pattern={String.raw`.*\S.*`}
                />
              </Field>
              <Field id={`${id}-purpose`} label={<Trans>What the team is for</Trans>}>
                <Input id={`${id}-purpose`} name="purpose" maxLength={2000} />
              </Field>
              <div className="grid gap-4 sm:grid-cols-2">
                <Field id={`${id}-harness`} label={<Trans>Harness</Trans>}>
                  <select
                    id={`${id}-harness`}
                    value={chosen}
                    onChange={(event) => setHarness(event.target.value as Harness)}
                    className={controlClass}
                  >
                    {harnesses.map((entry) => (
                      <option key={entry} value={entry}>
                        {i18n._(harnessLabels[entry])}
                      </option>
                    ))}
                  </select>
                </Field>
                <Field id={`${id}-access`} label={<Trans>Repository access</Trans>}>
                  <select
                    id={`${id}-access`}
                    name="access"
                    defaultValue="write"
                    className={controlClass}
                  >
                    {accessOptions.map((entry) => (
                      <option key={entry} value={entry}>
                        {i18n._(accessLabels[entry])}
                      </option>
                    ))}
                  </select>
                </Field>
              </div>
              <Field id={`${id}-lead`} label={<Trans>Lead's name</Trans>}>
                <Input id={`${id}-lead`} name="lead" defaultValue={t`Lead`} maxLength={200} />
              </Field>
              <div className="grid gap-4 sm:grid-cols-[2fr_1fr]">
                <Field
                  id={`${id}-model`}
                  label={<Trans>Lead's model</Trans>}
                  hint={
                    chosen === "oh_my_pi" ? (
                      <PiModelHint logins={piLogins} />
                    ) : (
                      <Trans>Leave blank for the harness's own default.</Trans>
                    )
                  }
                >
                  <Input
                    id={`${id}-model`}
                    name="model"
                    maxLength={200}
                    placeholder={t`For example ${modelExamples[chosen]}`}
                    autoCapitalize="off"
                    spellCheck={false}
                    aria-describedby={`${id}-model-hint`}
                  />
                </Field>
                <Field id={`${id}-effort`} label={<Trans>Effort</Trans>}>
                  <select
                    id={`${id}-effort`}
                    name="effort"
                    defaultValue=""
                    className={controlClass}
                  >
                    <option value="">{t`Harness default`}</option>
                    <option value="low">{t`Low`}</option>
                    <option value="medium">{t`Medium`}</option>
                    <option value="high">{t`High`}</option>
                  </select>
                </Field>
              </div>
            </fieldset>
            {error && (
              <p role="alert" className="text-destructive">
                {error}
              </p>
            )}
            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                disabled={pending}
                onClick={() => setStep("choose")}
              >
                <Trans>Back</Trans>
              </Button>
              <Button type="submit" disabled={pending || !projectChosen}>
                {pending ? t`Hiring…` : name.trim() ? t`Hire ${name.trim()}` : t`Hire the team`}
              </Button>
            </DialogFooter>
          </form>
        )}
        {step === "template" && (
          <TemplateHire
            template={choice}
            projectId={projectChosen}
            parentTeamId={parentTeam?.id}
            onBack={() => setStep("choose")}
            onHired={hired}
          />
        )}
      </DialogContent>
      {importing && (
        <ImportDialog
          open
          onOpenChange={setImporting}
          onOpen={(slug) => {
            setImporting(false);
            setChoice(slug);
          }}
        />
      )}
    </Dialog>
  );
}

function Choice({
  name,
  value,
  checked,
  onChange,
  title,
  detail,
  mark,
}: {
  name: string;
  value: string;
  checked: boolean;
  onChange: (value: string) => void;
  title: string;
  detail?: string;
  mark?: React.ReactNode;
}) {
  return (
    <label className="flex cursor-pointer items-start gap-3 rounded-lg border px-3 py-2.5 text-sm has-checked:border-foreground has-checked:bg-accent/50">
      <input
        type="radio"
        name={name}
        value={value}
        checked={checked}
        onChange={() => onChange(value)}
        className="mt-1"
      />
      <span className="min-w-0 flex-1">
        <span className="flex flex-wrap items-center gap-2 font-medium">
          {title}
          {mark}
        </span>
        {detail && <span className="block text-xs text-muted-foreground">{detail}</span>}
      </span>
    </label>
  );
}

function PiModelHint({
  logins,
}: {
  logins: { id: string; provider: string; workerName: string }[];
}) {
  return (
    <>
      <Trans>
        Write it as provider/model. The provider must be the oh-my-pi login the worker uses, or the
        team's runs wait.
      </Trans>{" "}
      {logins.length ? (
        logins.map((login, index) => (
          <span key={login.id} data-pi-login={login.provider}>
            {index > 0 && " "}
            <Trans>
              {login.workerName} uses <span className="font-mono">{login.provider}</span>.
            </Trans>
          </span>
        ))
      ) : (
        <Trans>No worker has chosen an oh-my-pi login yet.</Trans>
      )}
    </>
  );
}
