import type { components } from "@gremlet/api-client";
import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { Trans, useLingui } from "@lingui/react/macro";
import { History } from "lucide-react";
import { useState } from "react";
import { formatBytes } from "../company/workspace/format";

type Leftover = components["schemas"]["LeftoverCheckpoint"];

/**
 * The work a worker kept after its run was force-ended and it came back (US-25.4): the issue
 * offers it, and a person starts the next run from it or discards it. Each choice that loses
 * work asks first and says what is lost.
 */
export function LeftoverOffer({
  leftovers,
  workerName,
  onDecide,
}: {
  leftovers: Leftover[];
  workerName: (id: string) => string | undefined;
  onDecide: (id: string, take: boolean) => Promise<string | undefined>;
}) {
  const { i18n, t } = useLingui();
  const [busy, setBusy] = useState<string>();
  const [problem, setProblem] = useState<string>();
  const [asking, setAsking] = useState<{ leftover: Leftover; take: boolean }>();
  if (leftovers.length === 0) return null;
  const nameOf = (leftover: Leftover) =>
    (leftover.worker_id && workerName(leftover.worker_id)) || t`A worker`;
  const decide = async (id: string, take: boolean) => {
    setAsking(undefined);
    setBusy(id);
    setProblem(undefined);
    const failed = await onDecide(id, take);
    setBusy(undefined);
    if (failed !== undefined) setProblem(failed || t`That did not work. Try again.`);
  };
  const choose = (leftover: Leftover, take: boolean) => {
    if (take && !leftover.superseded) void decide(leftover.id, true);
    else setAsking({ leftover, take });
  };
  return (
    <div
      role="status"
      data-leftover-offer
      className="flex flex-col gap-2 border-b border-border bg-muted/60 px-3 py-2 text-sm sm:px-5"
    >
      {leftovers.map((leftover) => {
        const worker = nameOf(leftover);
        const size = formatBytes(leftover.size, i18n.locale);
        const when = i18n.date(new Date(leftover.created_at), {
          dateStyle: "medium",
          timeStyle: "short",
        });
        return (
          <div
            key={leftover.id}
            data-leftover={leftover.id}
            className="flex flex-wrap items-center gap-x-3 gap-y-1"
          >
            <History aria-hidden className="size-4 shrink-0" />
            <span className="min-w-0 flex-1">
              <Trans>
                {worker} came back after its run was ended and kept its work ({size}, {when}).
              </Trans>{" "}
              {leftover.superseded ? (
                <Trans>The issue has newer work since, which starting from this sets aside.</Trans>
              ) : (
                <Trans>The next run can start from it.</Trans>
              )}
            </span>
            <Button
              variant="outline"
              size="sm"
              className="max-[760px]:min-h-11"
              disabled={busy !== undefined}
              onClick={() => choose(leftover, true)}
            >
              <Trans>Start from it</Trans>
            </Button>
            <Button
              variant="ghost"
              size="sm"
              className="max-[760px]:min-h-11"
              disabled={busy !== undefined}
              onClick={() => choose(leftover, false)}
            >
              <Trans>Discard</Trans>
            </Button>
          </div>
        );
      })}
      {problem && (
        <p role="alert" className="text-destructive">
          {problem}
        </p>
      )}
      {asking && (
        <Dialog open onOpenChange={(open) => !open && setAsking(undefined)}>
          <DialogContent data-leftover-confirm={asking.take ? "take" : "discard"}>
            <DialogHeader>
              <DialogTitle>
                {asking.take ? (
                  <Trans>Start from the older work?</Trans>
                ) : (
                  <Trans>Discard this work?</Trans>
                )}
              </DialogTitle>
              <DialogDescription>
                {asking.take ? (
                  <Trans>
                    The next run starts from what {nameOf(asking.leftover)} kept. The newer work the
                    issue has since is set aside and does not come back into the workspace.
                  </Trans>
                ) : (
                  <Trans>
                    What {nameOf(asking.leftover)} kept after its run was ended is lost: the next
                    run starts from the issue's latest work, and this cannot be taken back.
                  </Trans>
                )}
              </DialogDescription>
            </DialogHeader>
            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                className="max-[760px]:min-h-11"
                onClick={() => setAsking(undefined)}
              >
                <Trans>Keep it offered</Trans>
              </Button>
              <Button
                type="button"
                variant={asking.take ? "default" : "destructive"}
                className="max-[760px]:min-h-11"
                onClick={() => decide(asking.leftover.id, asking.take)}
              >
                {asking.take ? <Trans>Start from it</Trans> : <Trans>Discard it</Trans>}
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      )}
    </div>
  );
}
