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

export function AddProjectDialog({ onCreated }: { onCreated: (project: Project) => void }) {
  const { t } = useLingui();
  const id = useId();
  const nameInput = useRef<HTMLInputElement>(null);
  const submitting = useRef(false);
  const [open, setOpen] = useState(false);
  const [remote, setRemote] = useState("");
  const [failed, setFailed] = useState(false);
  const createProject = useCreateProject();
  const pending = createProject.isPending;

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitting.current) return;

    const form = new FormData(event.currentTarget);
    const name = String(form.get("name") ?? "").trim();
    const key = String(form.get("key") ?? "")
      .trim()
      .toUpperCase();
    const defaultPool = String(form.get("default-pool") ?? "").trim();
    const remoteUrl = remote.trim();
    const branch = String(form.get("branch") ?? "").trim();
    submitting.current = true;
    setFailed(false);

    try {
      const project = await createProject.mutateAsync({
        name,
        key: key || null,
        default_pool: defaultPool || null,
        repository: remoteUrl
          ? { provider: "git", remote_url: remoteUrl, default_branch: branch || undefined }
          : null,
      });
      setOpen(false);
      setRemote("");
      onCreated(project);
    } catch {
      setFailed(true);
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
          setRemote("");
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
            <Trans>Set up a place for your teams and issues. A repository is optional.</Trans>
          </DialogDescription>
        </DialogHeader>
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
                    Start with a letter, up to 10 letters and digits. Leave blank to generate one.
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
            {remote.trim() && (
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
      </DialogContent>
    </Dialog>
  );
}
