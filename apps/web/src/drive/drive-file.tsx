import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { useNavigate } from "@tanstack/react-router";
import { useContext, useState } from "react";
import { toast } from "sonner";
import { ApiSessionContext } from "../api-session";
import { Markdown } from "../issue-view/markdown";
import { parseBlocks } from "../issue-view/markdown-model";
import { addressOf, type DriveTarget } from "./drive-address";
import { LinkButton } from "./drive-link";
import {
  type DriveFile,
  type DriveFileContent,
  fileName,
  formatSize,
  isMarkdownFile,
  shownLimitBytes,
} from "./drive-model";
import { AuthorLine, ProvenanceMark, useWhen, useWho } from "./drive-people";
import { useDriveDelete, useDriveFile, useDriveHistory, useDriveRestore } from "./drive-queries";
import { WriteDialog } from "./drive-write";

function download(content: DriveFileContent) {
  const bytes =
    content.text !== null && content.text !== undefined
      ? new TextEncoder().encode(content.text)
      : Uint8Array.from(atob(content.content_base64 ?? ""), (char) => char.charCodeAt(0));
  const url = URL.createObjectURL(new Blob([bytes], { type: content.file.media_type }));
  const link = document.createElement("a");
  link.href = url;
  link.download = fileName(content.file.path);
  link.click();
  URL.revokeObjectURL(url);
}

function Body({ content }: { content: DriveFileContent }) {
  const { t } = useLingui();
  const [source, setSource] = useState(false);
  const { file } = content;
  const text = content.text ?? null;
  if (text === null)
    return (
      <p className="mt-4 text-sm text-muted-foreground" data-drive-body="binary">
        <Trans>
          Not a text file: {file.media_type}, {formatSize(file.size)}.
        </Trans>{" "}
        <Button size="sm" variant="outline" onClick={() => download(content)}>
          <Trans>Download</Trans>
        </Button>
      </p>
    );
  if (file.size > shownLimitBytes)
    return (
      <p className="mt-4 text-sm text-muted-foreground" data-drive-body="large">
        <Trans>
          Larger than 1 MB, so it is not shown here. A team cannot read it with drive_read either:
          it reads it from its workspace.
        </Trans>{" "}
        <Button size="sm" variant="outline" onClick={() => download(content)}>
          <Trans>Download</Trans>
        </Button>
      </p>
    );
  if (!isMarkdownFile(file))
    return (
      <pre
        className="mt-4 font-serif text-sm whitespace-pre-wrap wrap-anywhere"
        data-drive-body="text"
      >
        {text}
      </pre>
    );
  return (
    <div className="mt-4" data-drive-body="markdown">
      <div role="tablist" aria-label={t`View`} className="mb-3 flex gap-1">
        {[
          [false, t`Document`],
          [true, t`Source`],
        ].map(([value, label]) => (
          <Button
            key={String(value)}
            role="tab"
            size="sm"
            variant={source === value ? "secondary" : "ghost"}
            aria-selected={source === value}
            onClick={() => setSource(Boolean(value))}
          >
            {String(label)}
          </Button>
        ))}
      </div>
      {source ? (
        <pre className="font-mono text-xs whitespace-pre-wrap wrap-anywhere">{text}</pre>
      ) : (
        <Markdown blocks={parseBlocks(text).map((entry) => entry.block)} />
      )}
    </div>
  );
}

/** A version that replaced a newer one is never silent. */
function Replaced({
  target,
  file,
  version,
  mayWrite,
  restore,
}: {
  target: DriveTarget;
  file: DriveFile;
  version: DriveFileContent["version"];
  mayWrite: boolean;
  restore: (number: number) => void;
}) {
  const replaced = version.replaced_version;
  if (!replaced) return null;
  const started = version.started_from_version;
  return (
    <div
      className="mt-3 rounded-lg border border-border bg-muted/60 p-3 text-sm"
      data-drive-replaced={replaced}
    >
      <p>
        <strong>
          <Trans>Replaced version {replaced}.</Trans>
        </strong>{" "}
        {started ? (
          <Trans>
            The run started from version {started}. Version {replaced} was written while it was
            going, and the run’s file took its place when the run ended. Version {replaced} is kept.
          </Trans>
        ) : (
          <Trans>
            Version {replaced} was written while the run was going, and the run’s file took its
            place when the run ended. Version {replaced} is kept.
          </Trans>
        )}
      </p>
      <p className="mt-2 flex flex-wrap gap-2">
        <LinkButton
          variant="outline"
          to={addressOf(target, file.path, false)}
          search={{ version: replaced }}
        >
          <Trans>See version {replaced}</Trans>
        </LinkButton>
        {mayWrite && (
          <Button size="sm" variant="outline" onClick={() => restore(replaced)}>
            <Trans>Restore version {replaced}</Trans>
          </Button>
        )}
      </p>
    </div>
  );
}

function History({
  target,
  path,
  current,
  mayWrite,
  restore,
}: {
  target: DriveTarget;
  path: string;
  current: number;
  mayWrite: boolean;
  restore: (number: number) => void;
}) {
  const { t } = useLingui();
  const who = useWho();
  const when = useWhen();
  const history = useDriveHistory(target, path, true);
  const versions = history.data?.pages.flatMap((page) => page.versions) ?? [];
  return (
    <section aria-label={t`History`} className="mt-4 grid gap-2" data-drive-history>
      <h3 className="text-sm font-medium">
        <Trans>History</Trans>
      </h3>
      {history.isError ? (
        <p role="alert" className="text-sm">
          <Trans>The history could not be loaded.</Trans>
        </p>
      ) : !history.data ? (
        <Skeleton className="h-16 w-full" />
      ) : (
        <ul className="divide-y rounded-lg border">
          {versions.map((version) => (
            <li
              key={version.version}
              className="grid gap-1 p-3 text-sm"
              data-version={version.version}
            >
              <span className="flex flex-wrap items-center gap-2">
                <span className="font-medium">
                  <Trans>Version {version.version}</Trans>
                </span>
                {version.version === current && (
                  <Badge variant="secondary">
                    <Trans>Current</Trans>
                  </Badge>
                )}
                <ProvenanceMark provenance={version.provenance} />
              </span>
              <span className="text-xs text-muted-foreground">
                <AuthorLine author={version.written_by} at={version.created_at} /> ·{" "}
                {formatSize(version.size)}
              </span>
              {version.restored_from_version && (
                <span className="text-xs text-muted-foreground">
                  <Trans>Restored from version {version.restored_from_version}</Trans>
                </span>
              )}
              {version.replaced_version && (
                <span className="text-xs text-muted-foreground" data-history-replaced>
                  <strong>
                    <Trans>Replaced version {version.replaced_version}.</Trans>
                  </strong>{" "}
                  {version.started_from_version ? (
                    <Trans>
                      The run started from version {version.started_from_version}; version{" "}
                      {version.replaced_version} was written while it was going, and the run’s file
                      took its place when the run ended.
                    </Trans>
                  ) : (
                    <Trans>
                      Version {version.replaced_version} was written while the run was going, and
                      the run’s file took its place when the run ended.
                    </Trans>
                  )}
                </span>
              )}
              {version.version !== current && (
                <span className="flex flex-wrap gap-2">
                  <LinkButton
                    variant="outline"
                    to={addressOf(target, path, false)}
                    search={{ version: version.version }}
                  >
                    <Trans>View</Trans>
                  </LinkButton>
                  {mayWrite && (
                    <Button size="sm" variant="outline" onClick={() => restore(version.version)}>
                      <Trans>Restore</Trans>
                    </Button>
                  )}
                </span>
              )}
              <span className="sr-only">{who(version.written_by)}</span>
              <span className="sr-only">{when(version.created_at)}</span>
            </li>
          ))}
        </ul>
      )}
      {history.hasNextPage && (
        <Button
          size="sm"
          variant="outline"
          className="justify-self-start"
          disabled={history.isFetchingNextPage}
          onClick={() => void history.fetchNextPage()}
        >
          <Trans>Show older versions</Trans>
        </Button>
      )}
    </section>
  );
}

/** One file of a Drive: as written, an earlier version, or what is left of a deleted one. */
export function FileView({
  target,
  path,
  driveName,
  version,
  history,
  mayWrite,
}: {
  target: DriveTarget;
  path: string;
  driveName: string;
  version?: number;
  history: boolean;
  mayWrite: boolean;
}) {
  const { t } = useLingui();
  const who = useWho();
  const when = useWhen();
  const query = useDriveFile(target, path, version);
  const restore = useDriveRestore(target, path);
  const remove = useDriveDelete(target);
  const navigate = useNavigate();
  const [editing, setEditing] = useState(false);
  const [pinned, setPinned] = useState<DriveFileContent>();
  const latest = query.data?.state === "ready" ? query.data.content : undefined;
  const shown = version === undefined && pinned ? pinned : latest;
  if (version === undefined && latest && !pinned) setPinned(latest);
  const mine = useContext(ApiSessionContext)?.memberId;
  const newerOwn =
    version === undefined &&
    pinned &&
    latest &&
    latest.version.version > pinned.version.version &&
    !latest.version.written_by.team_id &&
    latest.version.written_by.member_id === mine;
  if (newerOwn && latest) setPinned(latest);
  const newer =
    version === undefined && pinned && latest && latest.version.version > pinned.version.version
      ? latest
      : undefined;
  const folder = path.includes("/") ? path.slice(0, path.lastIndexOf("/") + 1) : "";
  const back = (
    <LinkButton variant="ghost" to={addressOf(target, folder, true)}>
      <Trans>Back to the folder</Trans>
    </LinkButton>
  );

  const doRestore = (number: number) =>
    restore.mutate(number, {
      onSuccess: (file) => {
        toast.success(t`Restored as version ${file.version}.`);
      },
    });

  if (query.isError)
    return (
      <div className="grid gap-2">
        {back}
        <p role="alert" className="text-sm">
          <Trans>The file could not be loaded.</Trans>{" "}
          <Button size="sm" variant="outline" onClick={() => void query.refetch()}>
            <Trans>Try again</Trans>
          </Button>
        </p>
      </div>
    );
  if (!query.data)
    return (
      <div className="grid gap-2">
        {back}
        <Skeleton className="h-24 w-full" />
      </div>
    );
  if (query.data.state === "missing")
    return (
      <div className="grid gap-2" data-drive-file-state="missing">
        {back}
        <p className="text-sm">
          <Trans>
            No file at {path} in {driveName}’s Drive.
          </Trans>
        </p>
      </div>
    );
  if (query.data.state === "deleted") {
    const file = query.data.file;
    return (
      <div className="grid gap-2" data-drive-file-state="deleted">
        {back}
        <h2 className="font-medium">{fileName(path)}</h2>
        <p className="text-sm text-muted-foreground">
          <Trans>
            Deleted {file.deleted_at ? when(file.deleted_at) : ""}. Its versions are kept; restore
            one to bring the file back.
          </Trans>
        </p>
        <History target={target} path={path} current={0} mayWrite={mayWrite} restore={doRestore} />
        {restore.error && (
          <p role="alert" className="text-sm text-destructive">
            <Trans>Could not restore it.</Trans> {restore.error.message}
          </p>
        )}
      </div>
    );
  }
  if (!shown) return null;
  const { file, version: shownVersion } = shown;
  return (
    <div data-drive-file={file.path}>
      {back}
      <header className="mt-2">
        <h2 className="font-medium wrap-anywhere">{fileName(file.path)}</h2>
        <p className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
          <span>
            <Trans>
              Version {shownVersion.version} · {formatSize(shownVersion.size)} ·{" "}
              <AuthorLine author={shownVersion.written_by} at={shownVersion.created_at} />
            </Trans>
          </span>
          <ProvenanceMark
            provenance={version === undefined ? file.provenance : shownVersion.provenance}
          />
        </p>
        <p className="mt-2 flex flex-wrap gap-2">
          <LinkButton
            variant="outline"
            to={addressOf(target, file.path, false)}
            search={
              history
                ? version
                  ? { version }
                  : {}
                : { history: true, ...(version ? { version } : {}) }
            }
          >
            {history ? <Trans>Hide history</Trans> : <Trans>History</Trans>}
          </LinkButton>
          <Button size="sm" variant="outline" onClick={() => download(shown)}>
            <Trans>Download</Trans>
          </Button>
          {mayWrite && version === undefined && shown.text !== null && shown.text !== undefined && (
            <Button size="sm" variant="outline" onClick={() => setEditing(true)}>
              <Trans>Edit</Trans>
            </Button>
          )}
          {mayWrite && version === undefined && (
            <Button
              size="sm"
              variant="destructive"
              disabled={remove.isPending}
              onClick={() =>
                remove.mutate(file.path, {
                  onSuccess: () => {
                    toast(t`Deleted ${fileName(file.path)}.`, {
                      action: { label: t`Undo`, onClick: () => restore.mutate(file.version) },
                    });
                    void navigate({ to: addressOf(target, "", true) as never });
                  },
                })
              }
            >
              <Trans>Delete</Trans>
            </Button>
          )}
        </p>
      </header>
      {version !== undefined && (
        <p
          className="mt-3 flex flex-wrap items-center gap-2 rounded-lg bg-muted/60 px-3 py-2 text-sm"
          data-drive-earlier={version}
        >
          <span>
            <Trans>
              Version {version} of {file.version}, written by {who(shownVersion.written_by)} on{" "}
              {when(shownVersion.created_at)}.
            </Trans>
          </span>
          {mayWrite && (
            <Button size="sm" variant="outline" onClick={() => doRestore(version)}>
              <Trans>Restore as version {file.version + 1}</Trans>
            </Button>
          )}
          <LinkButton variant="ghost" to={addressOf(target, file.path, false)}>
            <Trans>Back to the current version</Trans>
          </LinkButton>
        </p>
      )}
      {newer && (
        <p
          role="status"
          className="mt-3 flex flex-wrap items-center gap-2 rounded-lg bg-muted/60 px-3 py-2 text-sm"
          data-drive-newer={newer.version.version}
        >
          <span>
            <Trans>
              {who(newer.version.written_by)} wrote version {newer.version.version} just now.
            </Trans>
          </span>
          <Button size="sm" variant="outline" onClick={() => setPinned(newer)}>
            <Trans>Show version {newer.version.version}</Trans>
          </Button>
        </p>
      )}
      {version === undefined && (
        <Replaced
          target={target}
          file={file}
          version={shownVersion}
          mayWrite={mayWrite}
          restore={doRestore}
        />
      )}
      {editing && (
        <WriteDialog
          target={target}
          open
          onOpenChange={setEditing}
          folder={folder}
          edit={{ path: file.path, version: shownVersion.version, text: shown.text ?? "" }}
          onWritten={() => undefined}
        />
      )}
      {remove.error && (
        <p role="alert" className="mt-3 text-sm text-destructive">
          <Trans>Could not delete it.</Trans> {remove.error.message}
        </p>
      )}
      <Body content={shown} />
      {restore.error && (
        <p role="alert" className="mt-3 text-sm text-destructive" data-drive-refusal>
          <Trans>Could not restore it.</Trans>{" "}
          <span className="font-mono">{restore.error.message}</span>
        </p>
      )}
      {history && (
        <History
          target={target}
          path={file.path}
          current={file.version}
          mayWrite={mayWrite}
          restore={doRestore}
        />
      )}
    </div>
  );
}
