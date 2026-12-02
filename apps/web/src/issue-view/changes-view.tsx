import { Button } from "@gremlet/ui/components/button";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { SafeLink, safeHref } from "../safe-link";
import {
  type ChangeDiff,
  type ChangeDocument,
  type ChangedFile,
  type ChangeScope,
  type ChangesReport,
  firstScope,
  pushState,
  type RepositoryChanges,
  repositoryKey,
  repositoryName,
  sumLines,
} from "./changes-model";
import { FileDiff } from "./diff-view";
import { ChangedDocumentView } from "./document-view";
import { type FileChange, unifiedHunks } from "./file-changes";
import type { Deliverable } from "./queries";

export type LoadDiff = (request: {
  repositoryId: string | null;
  scope: ChangeScope;
  path: string;
  runId: string | null;
}) => Promise<ChangeDiff>;

export type LoadDocument = (request: {
  repositoryId: string | null;
  scope: ChangeScope;
  path: string;
  runId: string | null;
}) => Promise<ChangeDocument>;

type Reading = Parameters<LoadDocument>[0];

const kib = (bytes: number | null | undefined) =>
  bytes == null ? null : Math.max(1, Math.round(bytes / 1024));

function fileChangeOf(diff: ChangeDiff): FileChange {
  const kind =
    diff.status === "added" || diff.status === "untracked"
      ? "create"
      : diff.status === "deleted"
        ? "delete"
        : diff.status === "renamed"
          ? "rename"
          : "edit";
  return {
    path: diff.path,
    kind,
    ...(diff.old_path ? { from: diff.old_path } : {}),
    hunks: unifiedHunks(diff.diff ?? ""),
  };
}

function Counts({ file }: { file: ChangedFile }) {
  const { t } = useLingui();
  if (file.binary) return <span className="text-xs text-muted-foreground">{t`binary`}</span>;
  return (
    <span className="flex gap-1.5 text-xs tabular-nums">
      {(file.additions ?? 0) > 0 && <span className="text-diff-add">+{file.additions}</span>}
      {(file.deletions ?? 0) > 0 && <span className="text-diff-del">−{file.deletions}</span>}
    </span>
  );
}

function DiffBody({
  file,
  repository,
  scope,
  runId,
  load,
}: {
  file: ChangedFile;
  repository: RepositoryChanges;
  scope: ChangeScope;
  runId: string | null;
  load: LoadDiff;
}) {
  const { t } = useLingui();
  const enabled = file.diff === "stored";
  const query = useQuery({
    queryKey: ["issue-change-diff", runId, repositoryKey(repository), scope, file.path],
    enabled,
    retry: false,
    staleTime: Number.POSITIVE_INFINITY,
    queryFn: () =>
      load({ repositoryId: repository.repository_id ?? null, scope, path: file.path, runId }),
  });
  const note = (text: string) => (
    <p className="px-3 py-2 text-xs text-muted-foreground" data-diff-note={file.diff}>
      {text}
    </p>
  );
  if (file.diff === "binary" || file.binary)
    return note(t`A binary file. Only its status is shown.`);
  if (file.diff === "too_large") {
    const size = kib(file.diff_bytes);
    return note(
      size === null
        ? t`Not shown: this file's diff is over 256 KiB.`
        : t`Not shown: this file's diff is ${size} KiB, over the 256 KiB limit.`,
    );
  }
  if (file.diff === "not_stored")
    return note(t`Not shown: the report reached its size limit before this file's diff.`);
  if (query.isPending)
    return (
      <p
        role="status"
        className="px-3 py-2 text-xs text-muted-foreground"
      >{t`Loading the diff…`}</p>
    );
  if (query.isError)
    return (
      <p role="alert" className="px-3 py-2 text-xs text-muted-foreground">
        {t`Could not load this diff.`}
      </p>
    );
  if (query.data.state !== "stored" || query.data.diff === null)
    return note(t`Not shown: the platform holds no diff for this file.`);
  return <FileDiff change={fileChangeOf(query.data)} />;
}

function FileRow({
  file,
  repository,
  scope,
  runId,
  load,
  onRead,
}: {
  file: ChangedFile;
  repository: RepositoryChanges;
  scope: ChangeScope;
  runId: string | null;
  load: LoadDiff;
  onRead?: (request: Reading) => void;
}) {
  const { t } = useLingui();
  const [open, setOpen] = useState(false);
  const labels: Record<ChangedFile["status"], string> = {
    added: t`added`,
    modified: t`changed`,
    deleted: t`deleted`,
    renamed: t`renamed`,
    copied: t`copied`,
    type_changed: t`type changed`,
    untracked: t`new, not tracked`,
  };
  return (
    <li data-changed-file={file.path} className="border-b border-border last:border-b-0">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex w-full flex-wrap items-baseline gap-x-2 gap-y-0.5 px-3 py-2 text-start text-sm outline-none hover:bg-accent/40 focus-visible:ring-2 focus-visible:ring-ring"
      >
        <span className="w-24 shrink-0 text-xs text-muted-foreground">{labels[file.status]}</span>
        <code className="min-w-0 flex-1 font-mono text-xs break-all">
          {file.old_path ? `${file.old_path} → ${file.path}` : file.path}
        </code>
        <Counts file={file} />
      </button>
      {file.document && onRead && (
        <div className="px-3 pb-2">
          <Button
            size="sm"
            variant="outline"
            data-read-rendered={file.path}
            onClick={() =>
              onRead({
                repositoryId: repository.repository_id ?? null,
                scope,
                path: file.path,
                runId,
              })
            }
          >
            <Trans>Read rendered</Trans>
          </Button>
        </div>
      )}
      {open && (
        <div className="px-3 pb-3">
          <DiffBody file={file} repository={repository} scope={scope} runId={runId} load={load} />
        </div>
      )}
    </li>
  );
}

function Repository({
  repository,
  runId,
  load,
  onRead,
}: {
  repository: RepositoryChanges;
  runId: string | null;
  load: LoadDiff;
  onRead?: (request: Reading) => void;
}) {
  const { t } = useLingui();
  const [scope, setScope] = useState<ChangeScope>(() => firstScope(repository));
  const files = scope === "committed" ? repository.committed : repository.uncommitted;
  const pushed = pushState(repository);
  const total = sumLines(files);
  const scopes: { id: ChangeScope; label: string; count: number }[] = [
    { id: "committed", label: t`Committed`, count: repository.committed.length },
    { id: "uncommitted", label: t`Not committed`, count: repository.uncommitted.length },
  ];
  const nothing = repository.committed.length === 0 && repository.uncommitted.length === 0;
  return (
    <section
      data-repository={repositoryKey(repository)}
      className="flex flex-col gap-3 px-3 py-4 sm:px-5"
    >
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <h3 className="min-w-0 font-mono text-sm font-medium wrap-anywhere">
          {repositoryName(repository.remote_url)}
          {repository.path && (
            <span className="text-muted-foreground">{` / ${repository.path}`}</span>
          )}
        </h3>
        <span className="min-w-0 text-xs wrap-anywhere text-muted-foreground">
          {repository.branch ? (
            <Trans>
              <code className="font-mono">{repository.branch}</code> from{" "}
              <code className="font-mono">{repository.base_ref}</code>
            </Trans>
          ) : (
            <Trans>
              Detached from <code className="font-mono">{repository.base_ref}</code>
            </Trans>
          )}
        </span>
        <span className="text-xs text-muted-foreground" data-push-state={pushed}>
          {pushed === "never"
            ? t`Not pushed`
            : pushed === "behind"
              ? t`Not all commits are pushed`
              : t`Pushed`}
        </span>
      </div>
      {nothing ? (
        <p className="text-sm text-muted-foreground">
          {repository.commits.length > 0
            ? t`The branch has commits, but they change no file against ${repository.base_ref}.`
            : t`Nothing has changed here yet.`}
        </p>
      ) : (
        <>
          <div role="tablist" aria-label={t`Scope`} className="flex flex-wrap gap-1">
            {scopes.map((entry) => (
              <button
                key={entry.id}
                type="button"
                role="tab"
                aria-selected={scope === entry.id}
                onClick={() => setScope(entry.id)}
                className={
                  "rounded-full border px-3 py-1 text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring " +
                  (scope === entry.id
                    ? "border-foreground bg-accent"
                    : "border-border text-muted-foreground hover:bg-accent/40")
                }
              >
                {entry.label} <span className="tabular-nums">{entry.count}</span>
              </button>
            ))}
          </div>
          {files.length === 0 ? (
            <p className="text-sm text-muted-foreground">
              {scope === "committed"
                ? t`No commit changes a file yet.`
                : t`Everything is committed.`}
            </p>
          ) : (
            <>
              <p className="text-xs text-muted-foreground tabular-nums">
                <Plural value={files.length} one="# file changed" other="# files changed" />
                <span className="ms-2 text-diff-add">+{total.added}</span>
                <span className="ms-1.5 text-diff-del">−{total.removed}</span>
              </p>
              <ul className="rounded-md border border-border">
                {files.map((file) => (
                  <FileRow
                    key={scope + file.path}
                    file={file}
                    repository={repository}
                    scope={scope}
                    runId={runId}
                    load={load}
                    onRead={onRead}
                  />
                ))}
              </ul>
            </>
          )}
          {repository.files_truncated && (
            <p className="text-xs text-muted-foreground">
              <Trans>More than 1,000 files changed. The first 1,000 are listed.</Trans>
            </p>
          )}
        </>
      )}
      {repository.commits.length > 0 && (
        <details className="text-sm">
          <summary className="cursor-pointer text-xs text-muted-foreground max-[760px]:flex max-[760px]:min-h-11 max-[760px]:items-center">
            <Plural value={repository.commits.length} one="# commit" other="# commits" />
          </summary>
          <ul className="mt-2 flex flex-col gap-1.5">
            {repository.commits.map((commit) => (
              <li
                key={commit.sha}
                className="flex flex-wrap items-baseline gap-x-2"
                data-commit={commit.sha}
              >
                <code className="font-mono text-xs text-muted-foreground">
                  {commit.sha.slice(0, 7)}
                </code>
                <span className="min-w-0 flex-1 wrap-anywhere">{commit.subject}</span>
                <span className="text-xs text-muted-foreground">{commit.author_name}</span>
              </li>
            ))}
          </ul>
          {repository.commits_truncated && (
            <p className="mt-1 text-xs text-muted-foreground">
              <Trans>More than 200 commits. The newest 200 are listed.</Trans>
            </p>
          )}
        </details>
      )}
    </section>
  );
}

function ReadingDocument({
  request,
  load,
  onBack,
}: {
  request: Reading;
  load: LoadDocument;
  onBack: () => void;
}) {
  const query = useQuery({
    queryKey: [
      "issue-change-document",
      request.runId,
      request.repositoryId,
      request.scope,
      request.path,
    ],
    retry: false,
    staleTime: Number.POSITIVE_INFINITY,
    queryFn: () => load(request),
  });
  if (query.data) return <ChangedDocumentView document={query.data} onBack={onBack} />;
  return (
    <div className="px-3 py-4 sm:px-5">
      <Button size="sm" variant="ghost" onClick={onBack} data-document-back>
        <Trans>Back to the changes</Trans>
      </Button>
      <p
        role={query.isError ? "alert" : "status"}
        className="px-5 py-10 text-center text-sm text-muted-foreground"
      >
        {query.isError ? (
          <Trans>Could not load this document.</Trans>
        ) : (
          <Trans>Loading the document…</Trans>
        )}
      </p>
    </div>
  );
}

/**
 * What an issue has changed, as the platform stored it at the end of a run. It reads the same
 * while the worker is offline, the workspace is parked, or it has been released.
 */
function PullRequests({
  items,
  repositories,
  onOpenDeliverable,
}: {
  items: Deliverable[];
  repositories: RepositoryChanges[];
  onOpenDeliverable?: (id: string) => void;
}) {
  const { t } = useLingui();
  const pulls = items.filter((item) => item.pull_request);
  if (pulls.length === 0) return null;
  const states = {
    open: t`Open`,
    merged: t`Merged. The change is in the base branch.`,
    closed: t`Closed without merging.`,
  } as Record<string, string>;
  const reviews = {
    submitted: t`Waiting for review`,
    approved: t`Approved`,
    changes_requested: t`Changes requested`,
    withdrawn: t`Withdrawn`,
  };
  return (
    <ul className="divide-y divide-border border-b border-border" data-pull-requests>
      {pulls.map(({ id, pull_request, repository_id, state }) => {
        if (!pull_request) return null;
        const repository =
          repositories.find((entry) => repository_id && entry.repository_id === repository_id) ??
          (repositories.length === 1 ? repositories[0] : undefined);
        const reported = repository?.head_sha;
        const differs = Boolean(reported) && reported !== pull_request.head_sha;
        const unpushed = repository ? pushState(repository) !== "pushed" : false;
        return (
          <li
            key={id}
            data-pull-request={pull_request.number}
            className="flex flex-wrap items-baseline gap-x-3 gap-y-1 px-3 py-3 text-sm sm:px-5"
          >
            <span className="font-medium">
              <Trans>Pull request #{pull_request.number}</Trans>
            </span>
            <span
              className="text-xs text-muted-foreground"
              data-pull-request-state={pull_request.state}
            >
              {states[pull_request.state] ?? pull_request.state}
            </span>
            <code className="font-mono text-xs text-muted-foreground">
              {pull_request.head_sha.slice(0, 7)}
            </code>
            {safeHref(pull_request.url) && (
              <SafeLink
                href={pull_request.url}
                target="_blank"
                className="text-xs text-link underline-offset-4 hover:underline"
              >
                <Trans>Open on GitHub</Trans>
              </SafeLink>
            )}
            {onOpenDeliverable && (
              <button
                type="button"
                className="text-xs font-medium underline-offset-4 hover:underline"
                data-pull-request-review={state}
                onClick={() => onOpenDeliverable(id)}
              >
                {reviews[state]}
              </button>
            )}
            {differs && (
              <p className="basis-full text-xs text-muted-foreground" data-pull-request-differs>
                {unpushed
                  ? t`The pull request is at ${pull_request.head_sha.slice(0, 7)}. This report is at ${(reported ?? "").slice(0, 7)}: the newer commits are not pushed.`
                  : t`The pull request is at ${pull_request.head_sha.slice(0, 7)}. This report is at ${(reported ?? "").slice(0, 7)}: the pull request has newer commits than this report.`}
              </p>
            )}
          </li>
        );
      })}
    </ul>
  );
}

export function ChangesView({
  report,
  load,
  loadDocument,
  workerName,
  workerOffline = false,
  onRun,
  pullRequests = [],
  onOpenDeliverable,
}: {
  onOpenDeliverable?: (id: string) => void;
  pullRequests?: Deliverable[];
  report: ChangesReport;
  load: LoadDiff;
  loadDocument?: LoadDocument;
  workerName?: string;
  workerOffline?: boolean;
  onRun?: (runId: string) => void;
}) {
  const { i18n, t } = useLingui();
  const [reading, setReading] = useState<Reading>();
  const when = (iso: string) => new Date(iso).toLocaleString(i18n.locale);
  if (reading && loadDocument)
    return (
      <ReadingDocument request={reading} load={loadDocument} onBack={() => setReading(undefined)} />
    );
  if (!report.run_id || !report.reported_at)
    return (
      <>
        <PullRequests
          items={pullRequests}
          repositories={[]}
          onOpenDeliverable={onOpenDeliverable}
        />
        <p
          role="status"
          className="px-5 py-10 text-center text-sm text-muted-foreground"
          data-changes-state="none"
        >
          <Trans>
            No run has finished yet, so there is nothing to show. Changes appear after a run ends.
          </Trans>
        </p>
      </>
    );
  const note =
    report.workspace === "released"
      ? t`The workspace is released. This is the report stored when it ended.`
      : workerOffline
        ? t`${workerName ?? t`The worker`} is offline. This is its report; later edits arrive when it reconnects.`
        : report.workspace === "held"
          ? t`New edits appear here when the next run ends.`
          : undefined;
  return (
    <div data-changes-state="report" className="flex flex-col divide-y divide-border">
      <PullRequests
        items={pullRequests}
        repositories={report.repositories}
        onOpenDeliverable={onOpenDeliverable}
      />
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 px-3 py-3 text-xs text-muted-foreground sm:px-5">
        <span>
          <Trans>As of the report at {when(report.reported_at ?? "")}</Trans>
        </span>
        {report.reports.length > 1 && onRun && (
          <label className="flex items-baseline gap-1">
            <span>
              <Trans>Run</Trans>
            </span>
            <select
              value={report.run_id}
              onChange={(event) => onRun(event.target.value)}
              className="rounded border border-border bg-background px-1 py-0.5"
            >
              {report.reports.map((entry) => (
                <option key={entry.run_id} value={entry.run_id}>
                  {when(entry.reported_at)}
                </option>
              ))}
            </select>
          </label>
        )}
        {note && <span data-changes-note>{note}</span>}
      </div>
      {report.repositories.length === 0 ? (
        <p className="px-5 py-8 text-center text-sm text-muted-foreground">
          <Trans>This run reported no repository, so it changed none.</Trans>
        </p>
      ) : (
        report.repositories.map((repository) => (
          <Repository
            key={repositoryKey(repository) + repository.path}
            repository={repository}
            runId={report.run_id ?? null}
            load={load}
            onRead={loadDocument ? setReading : undefined}
          />
        ))
      )}
    </div>
  );
}
