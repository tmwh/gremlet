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
import { type FormEvent, useId, useState } from "react";
import { toast } from "sonner";
import type { DriveTarget } from "./drive-address";
import { pathProblem } from "./drive-path-error";
import { useDriveWrite } from "./drive-queries";

const uploadLimitBytes = 10 * 1024 * 1024;

function toBase64(bytes: Uint8Array) {
  let binary = "";
  for (let at = 0; at < bytes.length; at += 0x8000)
    binary += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  return btoa(binary);
}

// A write that would take the organization past its Drive quota is refused with `drive_full` and
// the numbers behind it. It shares the 409 status with a version conflict, so the message decides:
// reading it as a conflict would send a person to open a file that is not there.
const fullProblem = (error: unknown) => {
  const { code, message } = error as { code?: string; message?: string };
  const detail = message ?? "";
  const at = detail.indexOf("drive_full:");
  if (code !== "drive_full" && at < 0) return null;
  const rest = (at < 0 ? detail : detail.slice(at + "drive_full:".length)).trim();
  return rest ? rest.charAt(0).toUpperCase() + rest.slice(1) : null;
};

const field =
  "w-full min-w-0 rounded-lg border border-input bg-transparent px-2.5 py-1 text-base max-[760px]:min-h-11 outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 md:text-sm";

/** Writes one file: a new one at a path in the folder, or the next version of the one that is open. */
export function WriteDialog({
  target,
  open,
  onOpenChange,
  folder,
  edit,
  onWritten,
}: {
  target: DriveTarget;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  folder: string;
  edit?: { path: string; version: number; text: string };
  onWritten: (path: string) => void;
}) {
  const { t, i18n } = useLingui();
  const write = useDriveWrite(target);
  const pathId = useId();
  const textId = useId();
  const fileId = useId();
  const [path, setPath] = useState(edit?.path ?? folder);
  const [text, setText] = useState(edit?.text ?? "");
  const [upload, setUpload] = useState<File | null>(null);
  const [problem, setProblem] = useState<{ text: string; full?: string } | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setProblem(null);
    if (upload && upload.size > uploadLimitBytes) {
      setProblem({ text: t`A file can be at most 10 MB.` });
      return;
    }
    try {
      const body = upload
        ? {
            contentBase64: toBase64(new Uint8Array(await upload.arrayBuffer())),
            mediaType: upload.type || undefined,
          }
        : { text };
      const saved = await write.mutateAsync({
        path: path.trim(),
        ...body,
        expectedVersion: edit ? edit.version : 0,
      });
      toast.success(t`Saved as version ${saved.version}.`);
      onOpenChange(false);
      onWritten(saved.path);
    } catch (error) {
      const detail = error instanceof Error ? error.message : "";
      const full = fullProblem(error);
      const known = full ? null : pathProblem(detail);
      const status = (error as { status?: number }).status;
      setProblem(
        full
          ? { text: t`The organization’s Drives are full.`, full }
          : {
              text: known
                ? i18n._(known)
                : status === 409
                  ? edit
                    ? t`Someone saved a newer version while you were editing. Close this, read it, and make your change again.`
                    : t`A file is already at that path. Open it and edit it instead.`
                  : detail || t`The file could not be saved.`,
            },
      );
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{edit ? <Trans>Edit file</Trans> : <Trans>New file</Trans>}</DialogTitle>
          <DialogDescription>
            <Trans>Every earlier version is kept.</Trans>
          </DialogDescription>
        </DialogHeader>
        <form className="grid min-w-0 gap-3" onSubmit={(event) => void submit(event)}>
          <label htmlFor={pathId} className="text-sm">
            <Trans>Path</Trans>
          </label>
          <input
            id={pathId}
            className={field}
            value={path}
            readOnly={Boolean(edit)}
            required
            spellCheck={false}
            autoCapitalize="off"
            onChange={(event) => setPath(event.target.value)}
          />
          {!upload && (
            <>
              <label htmlFor={textId} className="text-sm">
                <Trans>Text</Trans>
              </label>
              <textarea
                id={textId}
                className={`${field} min-h-32 font-mono sm:min-h-48`}
                value={text}
                onChange={(event) => setText(event.target.value)}
              />
            </>
          )}
          {!edit && (
            <>
              <label htmlFor={fileId} className="text-sm">
                <Trans>Or upload a file</Trans>
              </label>
              <input
                id={fileId}
                type="file"
                className="w-full min-w-0 text-sm"
                onChange={(event) => setUpload(event.target.files?.[0] ?? null)}
              />
            </>
          )}
          {problem && (
            <div
              role="alert"
              data-drive-problem={problem.full ? "full" : "refused"}
              className={
                problem.full
                  ? "grid gap-1 rounded-lg border border-destructive/40 bg-destructive/5 p-3 text-sm"
                  : "text-sm text-destructive"
              }
            >
              <span className={problem.full ? "font-medium" : undefined}>{problem.text}</span>
              {problem.full && <span className="text-muted-foreground">{problem.full}</span>}
            </div>
          )}
          <DialogFooter className="mx-0 mb-0 rounded-none border-0 bg-transparent p-0">
            <DialogClose
              render={<Button type="button" variant="outline" disabled={write.isPending} />}
            >
              <Trans>Cancel</Trans>
            </DialogClose>
            <Button type="submit" disabled={write.isPending}>
              <Trans>Save</Trans>
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
