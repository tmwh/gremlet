import { Button } from "@gremlet/ui/components/button";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { useNavigate } from "@tanstack/react-router";
import { FileText, Folder } from "lucide-react";
import { useState } from "react";
import { addressOf, type DriveTarget } from "./drive-address";
import { DriveLink } from "./drive-link";
import { crumbs, entriesOf, fileName, formatSize } from "./drive-model";
import { AuthorLine, useWhen, useWho } from "./drive-people";
import { useDriveList, useDriveUsage } from "./drive-queries";
import { WriteDialog } from "./drive-write";

function UsageMeter({ target }: { target: DriveTarget }) {
  const { t } = useLingui();
  const usage = useDriveUsage(target).data;
  if (!usage) return null;
  const used = formatSize(usage.used_bytes);
  if (!usage.quota_bytes)
    return (
      <p className="text-xs text-muted-foreground" data-drive-usage>
        <Trans>{used} used</Trans>
      </p>
    );
  const share = Math.min(100, Math.round((usage.used_bytes / usage.quota_bytes) * 100));
  return (
    <div className="grid gap-1" data-drive-usage>
      <div
        role="progressbar"
        aria-label={t`Drive space used`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={share}
        className="h-1.5 w-40 overflow-hidden rounded-full bg-muted"
      >
        <div className="h-full bg-primary" style={{ width: `${share}%` }} />
      </div>
      <p className="text-xs text-muted-foreground">
        <Trans>
          {used} of {formatSize(usage.quota_bytes)} used by every Drive of the organization
        </Trans>
      </p>
    </div>
  );
}

/** The folders and files at one place in a Drive, with the deleted files on request. */
export function FolderView({
  target,
  prefix,
  driveName,
  deleted,
  mayWrite,
}: {
  target: DriveTarget;
  prefix: string;
  driveName: string;
  deleted: boolean;
  mayWrite: boolean;
}) {
  const who = useWho();
  const when = useWhen();
  const navigate = useNavigate();
  const list = useDriveList(target, prefix, deleted);
  const [adding, setAdding] = useState(false);
  const here = addressOf(target, prefix, true);
  const all = list.data?.files ?? [];
  const kept = all.filter((file) => !file.deleted_at);
  const gone = all.filter((file) => file.deleted_at);
  const entries = entriesOf(kept, prefix);

  return (
    <div className="grid gap-3" data-drive-folder={prefix}>
      <nav aria-label="Folder" className="flex flex-wrap items-center gap-1 text-sm">
        <DriveLink
          to={addressOf(target)}
          className="inline-flex min-h-11 items-center text-link underline-offset-4 hover:underline sm:min-h-0"
        >
          {driveName}
        </DriveLink>
        {crumbs(prefix).map((crumb) => (
          <span key={crumb.prefix} className="flex items-center gap-1">
            <span aria-hidden>/</span>
            <DriveLink
              to={addressOf(target, crumb.prefix, true)}
              className="inline-flex min-h-11 items-center text-link underline-offset-4 hover:underline sm:min-h-0"
            >
              {crumb.name}
            </DriveLink>
          </span>
        ))}
      </nav>
      <div className="flex flex-wrap items-center gap-2">
        <UsageMeter target={target} />
        <span className="flex-1" />
        <DriveLink
          to={here}
          search={deleted ? {} : { deleted: true }}
          className="inline-flex min-h-11 items-center text-sm text-link underline-offset-4 hover:underline sm:min-h-0"
        >
          {deleted ? <Trans>Hide deleted files</Trans> : <Trans>Show deleted files</Trans>}
        </DriveLink>
        {mayWrite && (
          <Button size="sm" onClick={() => setAdding(true)}>
            <Trans>New file</Trans>
          </Button>
        )}
      </div>
      {list.isError ? (
        <p role="alert" className="text-sm">
          <Trans>The Drive could not be listed.</Trans>{" "}
          <Button size="sm" variant="outline" onClick={() => void list.refetch()}>
            <Trans>Try again</Trans>
          </Button>
        </p>
      ) : !list.data ? (
        <Skeleton className="h-24 w-full" />
      ) : entries.folders.length + entries.files.length === 0 && gone.length === 0 ? (
        <p className="text-sm text-muted-foreground" data-drive-empty>
          <Trans>Nothing in {driveName}’s Drive here yet.</Trans>
        </p>
      ) : (
        <ul className="divide-y rounded-lg border">
          {entries.folders.map((folder) => (
            <li key={folder.prefix}>
              <DriveLink
                to={addressOf(target, folder.prefix, true)}
                data-drive-entry={folder.prefix}
                className="flex min-h-11 items-center gap-2 px-3 py-2 text-sm hover:bg-muted/50"
              >
                <Folder className="size-4 text-muted-foreground" aria-hidden />
                <span className="flex-1">{folder.name}</span>
                <span className="text-xs text-muted-foreground">
                  <Trans>{folder.count} files</Trans>
                </span>
              </DriveLink>
            </li>
          ))}
          {entries.files.map((file) => (
            <li key={file.path}>
              <DriveLink
                to={addressOf(target, file.path, false)}
                data-drive-entry={file.path}
                className="flex min-h-11 flex-wrap items-center gap-x-2 gap-y-1 px-3 py-2 text-sm hover:bg-muted/50"
              >
                <FileText className="size-4 text-muted-foreground" aria-hidden />
                <span className="flex-1 wrap-anywhere">{fileName(file.path)}</span>
                {file.replaced_version ? (
                  <span
                    className="rounded-full border border-border px-2 py-0.5 text-xs text-muted-foreground"
                    data-drive-replaced={file.replaced_version}
                  >
                    <Trans>Replaced version {file.replaced_version}</Trans>
                  </span>
                ) : null}
                <span className="text-xs text-muted-foreground">
                  {formatSize(file.size)} · {who(file.written_by)} · {when(file.updated_at)}
                </span>
              </DriveLink>
            </li>
          ))}
          {gone.map((file) => (
            <li key={`deleted-${file.path}`}>
              <DriveLink
                to={addressOf(target, file.path, false)}
                data-drive-entry={file.path}
                data-drive-deleted
                className="flex min-h-11 flex-wrap items-center gap-x-2 px-3 py-2 text-sm text-muted-foreground hover:bg-muted/50"
              >
                <span className="flex-1 line-through wrap-anywhere" title={file.path}>
                  {file.path.startsWith(prefix) ? file.path.slice(prefix.length) : file.path}
                </span>
                {file.deleted_by && file.deleted_at && (
                  <span className="text-xs">
                    <Trans>
                      Deleted by <AuthorLine author={file.deleted_by} at={file.deleted_at} />
                    </Trans>
                  </span>
                )}
              </DriveLink>
            </li>
          ))}
        </ul>
      )}
      {list.data?.truncated && (
        <p className="text-sm text-muted-foreground" data-drive-truncated>
          <Trans>This folder holds more than 1,000 files. Open a subfolder to see the rest.</Trans>
        </p>
      )}
      {adding && (
        <WriteDialog
          target={target}
          open
          onOpenChange={setAdding}
          folder={prefix}
          onWritten={(path) => void navigate({ to: addressOf(target, path, false) as never })}
        />
      )}
    </div>
  );
}
