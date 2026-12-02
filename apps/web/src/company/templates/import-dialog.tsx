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
import { Trans, useLingui } from "@lingui/react/macro";
import { useId, useState } from "react";
import {
  type ImportPreview,
  type Template,
  type TemplateFile,
  TemplateRefusal,
  useTemplateActions,
} from "./template-api";
import { reason } from "./template-parts";
import { type PreviewEntry, TemplatePreview } from "./template-preview";

type Read = { name: string; file: TemplateFile };

// Reads a template file the way the platform writes it, or says in one sentence why it cannot.
export function readTemplateFile(text: string): TemplateFile | "unreadable" | "newer" | "damaged" {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return "unreadable";
  }
  if (!value || typeof value !== "object" || !("format" in value)) return "unreadable";
  const file = value as TemplateFile;
  if (typeof file.format !== "number") return "unreadable";
  if (file.format > 1) return "newer";
  if (!file.root?.template || !Array.isArray(file.templates) || !file.templates.length) {
    return "damaged";
  }
  return file;
}

// Import a template file: the platform's preview of what it adds, then the import against that
// preview. Nothing is hired by an import.
export function ImportDialog({
  open,
  onOpenChange,
  onOpen,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onOpen: (slug: string) => void;
}) {
  const { t } = useLingui();
  const id = useId();
  const actions = useTemplateActions();
  const [read, setRead] = useState<Read>();
  const [preview, setPreview] = useState<ImportPreview>();
  const [added, setAdded] = useState<Template[]>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [changed, setChanged] = useState(false);

  async function load(next: Read) {
    setRead(next);
    setPending(true);
    setError("");
    setChanged(false);
    try {
      setPreview(await actions.previewImport(next.file));
    } catch (refusal) {
      setPreview(undefined);
      const why = reason(refusal);
      setError(
        why
          ? `${why} ${t`Nothing was added. Fix the file where it was exported and import it again.`}`
          : t`Could not read what this file adds. Try again.`,
      );
    } finally {
      setPending(false);
    }
  }

  async function choose(file: File) {
    setPreview(undefined);
    setAdded(undefined);
    const result = readTemplateFile(await file.text());
    if (typeof result === "string") {
      setRead(undefined);
      setError(
        result === "newer"
          ? t`This file was made by a newer Gremlet. Nothing was added.`
          : result === "damaged"
            ? t`This template file is incomplete or damaged. Nothing was added.`
            : t`This is not a template file. Nothing was added.`,
      );
      return;
    }
    await load({ name: file.name, file: result });
  }

  async function apply() {
    if (!read || !preview) return;
    setPending(true);
    setError("");
    try {
      setAdded((await actions.importFile(read.file, preview.hash)).templates);
    } catch (refusal) {
      if (
        refusal instanceof TemplateRefusal &&
        refusal.status === 409 &&
        !preview.conflicts.length
      ) {
        setChanged(true);
      } else setError(reason(refusal) || t`Could not add the templates. Nothing was added.`);
    } finally {
      setPending(false);
    }
  }

  const adding = preview?.versions.filter((entry) => entry.action === "add") ?? [];
  const kept = preview?.versions.filter((entry) => entry.action === "skip") ?? [];
  const nameOf = (slug: string) =>
    read?.file.templates.find((entry) => entry.slug === slug)?.name ?? slug;
  const rootSlug = preview?.root.template ?? read?.file.root.template ?? "";
  const teams: PreviewEntry[] = (preview?.tree ?? []).map((node) => ({
    path: node.path,
    parentPath: node.parent_path,
    name: node.name,
    harness: node.harness,
    project: node.project
      ? t`in its own project, ${node.project.name}`
      : node.parent_path
        ? t`in its parent's project`
        : t`in the project it is hired into`,
    range:
      node.max_total != null ? { min: node.min_standing ?? 0, max: node.max_total } : undefined,
    pool: node.target_pool
      ? t`runs in the pool ${node.target_pool}`
      : t`pool not stated: the project's default pool`,
    repoAccess: node.repo_access ?? null,
    grants: node.grants,
    agents: node.agents,
    rules: node.rules,
  }));
  const versions = (preview?.versions ?? []).map((entry) => ({
    template: entry.template,
    name: nameOf(entry.template),
    version: entry.version,
    state: entry.action,
  }));

  return (
    <Dialog open={open} onOpenChange={(next) => !pending && onOpenChange(next)}>
      <DialogContent
        showCloseButton={false}
        className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-3xl"
      >
        <DialogHeader>
          <DialogTitle>
            <Trans>Import a template file</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              See what the file adds before anything is added. Importing hires nobody; hire from a
              template afterwards.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        {!added && (
          <div className="space-y-2">
            <label htmlFor={`${id}-file`} className="text-sm font-medium">
              <Trans>Template file</Trans>
            </label>
            <input
              id={`${id}-file`}
              type="file"
              accept=".json,application/json"
              disabled={pending}
              onChange={(event) => {
                const file = event.target.files?.[0];
                if (file) void choose(file);
              }}
              className="block w-full text-sm"
            />
            {pending && !preview && (
              <p role="status" className="text-sm text-muted-foreground">
                <Trans>Reading the file…</Trans>
              </p>
            )}
          </div>
        )}
        {preview && !added && (
          <div className="space-y-4" data-import-preview>
            <TemplatePreview
              title={read?.name}
              teams={teams}
              versions={versions}
              ranges={teams.flatMap(({ path, name, parentPath, range }) =>
                range && parentPath
                  ? [
                      {
                        key: path,
                        team: name,
                        parent: teams.find((team) => team.path === parentPath)?.name ?? parentPath,
                        ...range,
                      },
                    ]
                  : [],
              )}
              defaults={preview.defaults}
              hiring={false}
            />
            {preview.conflicts.length > 0 && (
              <div role="alert" data-import-conflicts>
                <h3 className="font-medium text-destructive">
                  <Trans>This file cannot be imported</Trans>
                </h3>
                <ul>
                  {preview.conflicts.map((entry) => (
                    <li key={`${entry.template}-${entry.version}`}>
                      {nameOf(entry.template)} {entry.version}: {entry.reason}
                    </li>
                  ))}
                </ul>
                <p>
                  <Trans>
                    Nothing is added. Fix the file where it was exported and import it again.
                  </Trans>
                </p>
              </div>
            )}
          </div>
        )}
        {added && (
          <p role="status" className="text-sm" data-import-result>
            {added.length ? (
              <Trans>
                Added{" "}
                {added.map((entry) => `${entry.name} version ${entry.current_version}`).join(", ")}.
              </Trans>
            ) : (
              <Trans>Everything in the file was already here. Nothing was changed.</Trans>
            )}
            {kept.length > 0 && (
              <>
                {" "}
                <Trans>
                  {kept
                    .map((entry) => `${nameOf(entry.template)} version ${entry.version}`)
                    .join(", ")}{" "}
                  was already here and was not changed.
                </Trans>
              </>
            )}
          </p>
        )}
        {changed && (
          <p role="alert" className="text-sm">
            <Trans>Something changed here since this preview. Nothing was added.</Trans>{" "}
            {read && (
              <Button variant="outline" size="sm" onClick={() => void load(read)}>
                <Trans>Preview again</Trans>
              </Button>
            )}
          </p>
        )}
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <DialogClose render={<Button variant="outline" disabled={pending} />}>
            {added ? <Trans>Close</Trans> : <Trans>Cancel</Trans>}
          </DialogClose>
          {added ? (
            <Button onClick={() => onOpen(rootSlug)}>
              <Trans>Open {nameOf(rootSlug)}</Trans>
            </Button>
          ) : (
            preview && (
              <Button
                disabled={pending || changed || preview.conflicts.length > 0 || !adding.length}
                onClick={() => void apply()}
              >
                {adding.length === 1 ? t`Add 1 template` : t`Add ${adding.length} templates`}
              </Button>
            )
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
