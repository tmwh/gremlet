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
import { accessLabels, harnessLabels } from "../teams/fields";
import {
  type ImportPreview,
  type Template,
  type TemplateFile,
  TemplateRefusal,
  useTemplateActions,
} from "./template-api";
import { DefaultLine } from "./template-hire";
import { reason } from "./template-parts";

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
  const { t, i18n } = useLingui();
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
      setError(reason(refusal) || t`Could not read what this file adds. Try again.`);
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
          <div className="grid gap-5 md:grid-cols-2" data-import-preview>
            <section className="space-y-2">
              <h3 className="font-medium">{read?.name}</h3>
              <ul className="space-y-1.5 text-sm">
                {preview.tree.map((node) => (
                  <li
                    key={node.path}
                    className="rounded-lg border px-3 py-2"
                    style={{ marginInlineStart: `${(node.path.split("/").length - 1) * 1.25}rem` }}
                    data-import-node={node.name}
                  >
                    <p className="font-medium">{node.name}</p>
                    <p className="text-xs text-muted-foreground">
                      {nameOf(node.template)} {node.version} · {i18n._(harnessLabels[node.harness])}
                      {node.max_total != null && (
                        <>
                          {" · "}
                          <Trans>
                            {node.min_standing ?? 0} at the start · up to {node.max_total}
                          </Trans>
                        </>
                      )}
                      {node.project && (
                        <>
                          {" · "}
                          <Trans>in its own project, {node.project.name}</Trans>
                        </>
                      )}
                    </p>
                    <p className="text-xs">
                      {node.agents
                        .map((agent) => [agent.name, agent.model].filter(Boolean).join(" · "))
                        .join(", ")}
                    </p>
                  </li>
                ))}
              </ul>
            </section>
            <section className="space-y-4 text-sm">
              <div>
                <h3 className="font-medium">
                  <Trans>Templates it brings</Trans>
                </h3>
                <ul className="text-muted-foreground">
                  {adding.map((entry) => (
                    <li key={`${entry.template}-${entry.version}`} data-import-add={entry.template}>
                      <Trans>
                        {nameOf(entry.template)} version {entry.version}, new here
                      </Trans>
                    </li>
                  ))}
                  {kept.map((entry) => (
                    <li key={`${entry.template}-${entry.version}`}>
                      <Trans>
                        {nameOf(entry.template)} version {entry.version}, already here and unchanged
                      </Trans>
                    </li>
                  ))}
                </ul>
              </div>
              <div>
                <h3 className="font-medium">
                  <Trans>What the teams may do</Trans>
                </h3>
                <ul className="text-muted-foreground">
                  {preview.tree.map((node) => (
                    <li key={node.path}>
                      {node.name}:{" "}
                      {node.repo_access
                        ? i18n._(accessLabels[node.repo_access])
                        : t`repository access not stated`}
                      {node.grants.length > 0 &&
                        `; ${node.grants.map((grant) => grant.capability).join(", ")}`}
                    </li>
                  ))}
                </ul>
              </div>
              {preview.defaults.length > 0 && (
                <div>
                  <h3 className="font-medium">
                    <Trans>What Gremlet fills in where the file says nothing</Trans>
                  </h3>
                  <ul className="text-xs text-muted-foreground">
                    {preview.defaults.map((entry) => (
                      <DefaultLine
                        key={`${entry.path}-${entry.field}`}
                        entry={entry}
                        team={
                          preview.tree.find((node) => node.path === entry.path)?.name ?? entry.path
                        }
                      />
                    ))}
                  </ul>
                </div>
              )}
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
                </div>
              )}
            </section>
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
