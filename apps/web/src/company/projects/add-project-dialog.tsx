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
import { Label } from "@gremlet/ui/components/label";
import { Trans, useLingui } from "@lingui/react/macro";
import { Plus } from "lucide-react";
import { type FormEvent, useId, useRef, useState } from "react";
import { type Project, useCreateProject } from "../queries";
import { HireDialog, useCanAddTeam } from "../teams/hire-dialog";
import { useGitHubInstallations, useInstallationRepositories } from "./github-repositories";
import { ProjectSetupStep } from "./project-setup-step";

// Adding a project in three steps: the project itself; who works on it, where a person who may
// hire picks a managing team with teams under it or one team in the hire dialog, or nobody yet;
// and what its teams use, the intake team and the project's budget.
export function AddProjectDialog({ onCreated }: { onCreated: (project: Project) => void }) {
  const { t } = useLingui();
  const id = useId();
  const nameInput = useRef<HTMLInputElement>(null);
  const submitting = useRef(false);
  const [open, setOpen] = useState(false);
  const [remote, setRemote] = useState("");
  const [installation, setInstallation] = useState("");
  const [githubRepository, setGitHubRepository] = useState<number | undefined>();
  const [failed, setFailed] = useState(false);
  const [created, setCreated] = useState<Project | null>(null);
  const [hiring, setHiring] = useState(false);
  const [step, setStep] = useState<"staffing" | "setup">("staffing");
  const canHire = useCanAddTeam();
  const installations = useGitHubInstallations(open);
  const repositories = useInstallationRepositories(installation || undefined);
  const chosen = repositories.data?.find(
    (entry) => entry.github_repository_id === githubRepository,
  );
  const createProject = useCreateProject();
  const pending = createProject.isPending;

  function finish(project: Project) {
    setOpen(false);
    setCreated(null);
    setHiring(false);
    setStep("staffing");
    onCreated(project);
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitting.current) return;

    const form = new FormData(event.currentTarget);
    const name = String(form.get("name") ?? "").trim();
    const key = String(form.get("key") ?? "")
      .trim()
      .toUpperCase();
    const defaultPool = String(form.get("default-pool") ?? "").trim();
    const remoteUrl = chosen?.remote_url ?? remote.trim();
    const branch = String(form.get("branch") ?? "").trim();
    submitting.current = true;
    setFailed(false);

    try {
      const project = await createProject.mutateAsync({
        name,
        key: key || null,
        default_pool: defaultPool || null,
        repository: chosen
          ? {
              provider: "github",
              remote_url: chosen.remote_url,
              github_repository_id: chosen.github_repository_id,
              default_branch: branch || chosen.default_branch,
            }
          : remoteUrl
            ? { provider: "git", remote_url: remoteUrl, default_branch: branch || undefined }
            : null,
      });
      setRemote("");
      setInstallation("");
      setGitHubRepository(undefined);
      if (canHire) setCreated(project);
      else finish(project);
    } catch {
      setFailed(true);
    } finally {
      submitting.current = false;
    }
  }

  return (
    <>
      <Dialog
        open={open && !hiring}
        onOpenChange={(next) => {
          if (submitting.current) return;
          if (!next && created) {
            finish(created);
            return;
          }
          setOpen(next);
          if (!next) {
            setRemote("");
            setInstallation("");
            setGitHubRepository(undefined);
            setFailed(false);
          }
        }}
      >
        <DialogTrigger render={<Button />}>
          <Plus aria-hidden />
          <Trans>Add a project</Trans>
        </DialogTrigger>
        <DialogContent
          initialFocus={nameInput}
          showCloseButton={false}
          className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-lg"
        >
          <DialogHeader>
            <DialogTitle>
              <Trans>Add a project</Trans>
            </DialogTitle>
            <DialogDescription>
              {created && step === "setup" ? (
                <Trans>Step 3 of 3: what the teams of {created.name} use, now and later.</Trans>
              ) : created ? (
                <Trans>Step 2 of 3: who works on {created.name}.</Trans>
              ) : canHire ? (
                <Trans>Step 1 of 3: the project. A repository is optional.</Trans>
              ) : (
                <Trans>Set up a place for your teams and issues. A repository is optional.</Trans>
              )}
            </DialogDescription>
          </DialogHeader>
          {created && step === "setup" ? (
            <ProjectSetupStep project={created} onDone={() => finish(created)} />
          ) : created ? (
            <section aria-label={t`Staffing`} className="space-y-4" data-step="staffing">
              <p className="text-sm">
                <Trans>
                  {created.name} is created. A team is hired into a project, and its issues wait
                  until one is.
                </Trans>
              </p>
              <ul className="space-y-1.5 text-sm text-muted-foreground">
                <li>
                  <Trans>
                    A managing team with teams under it, from a template: it hires the teams it
                    needs as work comes in.
                  </Trans>
                </li>
                <li>
                  <Trans>One team, from a template or set up by hand.</Trans>
                </li>
                <li>
                  <Trans>Nobody yet: hire later from the project's page.</Trans>
                </li>
              </ul>
              <DialogFooter>
                <Button variant="outline" onClick={() => setStep("setup")}>
                  <Trans>Not now</Trans>
                </Button>
                <Button onClick={() => setHiring(true)}>
                  <Trans>Hire into {created.name}</Trans>
                </Button>
              </DialogFooter>
            </section>
          ) : (
            <form onSubmit={submit} className="space-y-5" aria-busy={pending}>
              <fieldset disabled={pending} className="min-w-0 space-y-4">
                <div className="space-y-2">
                  <Label htmlFor={`${id}-name`}>
                    <Trans>Project name</Trans>
                  </Label>
                  <Input
                    ref={nameInput}
                    id={`${id}-name`}
                    name="name"
                    required
                    maxLength={200}
                    pattern={String.raw`.*\S.*`}
                  />
                </div>
                <div className="grid gap-4 sm:grid-cols-2">
                  <div className="space-y-2">
                    <Label htmlFor={`${id}-key`}>
                      <Trans>Issue key prefix</Trans>
                    </Label>
                    <Input
                      id={`${id}-key`}
                      name="key"
                      pattern="[A-Za-z][A-Za-z0-9]{0,9}"
                      maxLength={10}
                      autoCapitalize="characters"
                      spellCheck={false}
                      aria-describedby={`${id}-key-help`}
                    />
                    <p id={`${id}-key-help`} className="text-xs text-muted-foreground">
                      <Trans>
                        Start with a letter, up to 10 letters and digits. Leave blank to generate
                        one.
                      </Trans>
                    </p>
                  </div>
                  <div className="space-y-2">
                    <Label htmlFor={`${id}-pool`}>
                      <Trans>Default worker pool</Trans>
                    </Label>
                    <Input
                      id={`${id}-pool`}
                      name="default-pool"
                      maxLength={100}
                      aria-describedby={`${id}-pool-help`}
                    />
                    <p id={`${id}-pool-help`} className="text-xs text-muted-foreground">
                      <Trans>Leave blank to use any worker pool.</Trans>
                    </p>
                  </div>
                </div>
                {(installations.data?.length ?? 0) > 0 && (
                  <div className="space-y-2 rounded-lg border border-border p-3">
                    <Label htmlFor={`${id}-installation`}>
                      <Trans>GitHub repository</Trans>
                    </Label>
                    <select
                      id={`${id}-installation`}
                      aria-label={t`GitHub account`}
                      value={installation}
                      onChange={(event) => {
                        setInstallation(event.target.value);
                        setGitHubRepository(undefined);
                      }}
                      className="min-h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
                    >
                      <option value="">{t`No GitHub repository`}</option>
                      {installations.data?.map((entry) => (
                        <option key={entry.id} value={entry.id}>
                          {entry.account_login}
                        </option>
                      ))}
                    </select>
                    {installation && (
                      <select
                        aria-label={t`Repository`}
                        value={githubRepository ?? ""}
                        onChange={(event) =>
                          setGitHubRepository(
                            event.target.value ? Number(event.target.value) : undefined,
                          )
                        }
                        className="min-h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
                      >
                        <option value="">
                          {repositories.isPending ? t`Reading the repositories…` : t`One of them`}
                        </option>
                        {repositories.data?.map((entry) => (
                          <option
                            key={entry.github_repository_id}
                            value={entry.github_repository_id}
                          >
                            {entry.full_name}
                            {entry.private ? t` (private)` : ""}
                          </option>
                        ))}
                      </select>
                    )}
                    {repositories.isError && (
                      <p role="alert" className="text-xs text-destructive">
                        <Trans>
                          Could not read the repositories the App reaches. Try again, or use a
                          repository URL below.
                        </Trans>
                      </p>
                    )}
                  </div>
                )}
                <div className="space-y-2">
                  <Label htmlFor={`${id}-remote`}>
                    <Trans>Repository URL</Trans>
                  </Label>
                  <Input
                    id={`${id}-remote`}
                    value={remote}
                    onChange={(event) => setRemote(event.target.value)}
                    pattern={String.raw`\s*\S+\s*`}
                    maxLength={2000}
                    autoCapitalize="off"
                    spellCheck={false}
                    aria-describedby={`${id}-remote-help`}
                  />
                  <p id={`${id}-remote-help`} className="text-xs text-muted-foreground">
                    <Trans>
                      Use a plain git remote without credentials, or leave blank for no repository.
                    </Trans>
                  </p>
                </div>
                {(remote.trim() || chosen) && (
                  <div className="space-y-2">
                    <Label htmlFor={`${id}-branch`}>
                      <Trans>Default branch</Trans>
                    </Label>
                    <Input
                      id={`${id}-branch`}
                      name="branch"
                      placeholder="main"
                      maxLength={255}
                      autoCapitalize="off"
                      spellCheck={false}
                    />
                  </div>
                )}
              </fieldset>
              {failed && (
                <p role="alert" className="text-destructive">
                  <Trans>Could not create the project. Check the details and try again.</Trans>
                </p>
              )}
              <DialogFooter>
                <DialogClose render={<Button variant="outline" disabled={pending} />}>
                  <Trans>Cancel</Trans>
                </DialogClose>
                <Button type="submit" disabled={pending}>
                  {pending ? t`Creating project…` : t`Create project`}
                </Button>
              </DialogFooter>
            </form>
          )}
        </DialogContent>
      </Dialog>
      {created && (
        <HireDialog
          projectId={created.id}
          open={hiring}
          onOpenChange={(next) => {
            if (next) return;
            setHiring(false);
            setStep("setup");
          }}
          onCreated={() => undefined}
        />
      )}
    </>
  );
}
