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
import { type Team, useCompany, useCreateTeam, useProjects } from "../queries";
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

// Opens from its own button, or, given open and onOpenChange, from wherever the caller puts it,
// such as a team's row with parent set so the new team reports to that team.
export function AddTeamDialog({
  projectId,
  parent,
  onCreated,
  open: shown,
  onOpenChange,
}: {
  projectId?: string;
  parent?: Team;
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
  const [harness, setHarness] = useState<Harness>();
  const [error, setError] = useState("");
  const createTeam = useCreateTeam();
  const projects = useProjects();
  const workers = useWorkers();
  const logins = useAllWorkerLogins();
  const pending = createTeam.isPending;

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
      ? [{ id: login.id, provider: login.provider, hostname: worker.hostname }]
      : [];
  });
  const openProjects = (projects.data ?? []).filter((project) => !project.archived_at);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitting.current) return;
    const form = new FormData(event.currentTarget);
    const text = (field: string) => String(form.get(field) ?? "").trim();
    submitting.current = true;
    setError("");
    try {
      const team = await createTeam.mutateAsync({
        project_id: projectId ?? text("project"),
        ...(parent && { parent_team_id: parent.id }),
        name: text("name"),
        purpose: text("purpose") || null,
        harness: chosen,
        repo_access: text("access") as (typeof accessOptions)[number],
        lead: {
          name: text("lead") || t`Lead`,
          model: text("model") || null,
          effort: text("effort") || null,
        },
      });
      setOpen(false);
      setHarness(undefined);
      onCreated?.(team);
    } catch (refusal) {
      const reason = refusal instanceof Error ? refusal.message : "";
      setError(
        reason ? sentence(reason) : t`Could not add the team. Check the details and try again.`,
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
        if (!next) {
          setHarness(undefined);
          setError("");
        }
      }}
    >
      {shown === undefined && (
        <DialogTrigger render={<Button />}>
          <Plus aria-hidden />
          <Trans>Add a team</Trans>
        </DialogTrigger>
      )}
      <DialogContent
        initialFocus={nameInput}
        showCloseButton={false}
        className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-lg"
      >
        <DialogHeader>
          <DialogTitle>
            <Trans>Add a team</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              A team picks up the project's issues. Its lead runs on a worker with the harness you
              choose.
            </Trans>
            {parent && (
              <>
                {" "}
                <Trans>It reports to {parent.name}.</Trans>
              </>
            )}
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="space-y-5" aria-busy={pending}>
          <fieldset disabled={pending} className="min-w-0 space-y-4">
            {!projectId && (
              <Field id={`${id}-project`} label={<Trans>Project</Trans>}>
                <select id={`${id}-project`} name="project" required className={controlClass}>
                  {openProjects.map((project) => (
                    <option key={project.id} value={project.id}>
                      {project.name}
                    </option>
                  ))}
                </select>
              </Field>
            )}
            <Field id={`${id}-name`} label={<Trans>Team name</Trans>}>
              <Input
                ref={nameInput}
                id={`${id}-name`}
                name="name"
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
                <select id={`${id}-effort`} name="effort" defaultValue="" className={controlClass}>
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
            <DialogClose render={<Button variant="outline" disabled={pending} />}>
              <Trans>Cancel</Trans>
            </DialogClose>
            <Button type="submit" disabled={pending || (!projectId && !openProjects.length)}>
              {pending ? t`Adding team…` : t`Add team`}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function PiModelHint({ logins }: { logins: { id: string; provider: string; hostname: string }[] }) {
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
              {login.hostname} uses <span className="font-mono">{login.provider}</span>.
            </Trans>
          </span>
        ))
      ) : (
        <Trans>No worker has chosen an oh-my-pi login yet.</Trans>
      )}
    </>
  );
}
