import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";
import type { Team } from "../company/queries";
import { useMembers } from "../issue-view/queries";
import type { Issue } from "../use-issue-list";
import { AskLine, MoveDialog, useTargetName } from "./move-dialog";
import {
  isLive,
  leftBehind,
  MoveError,
  useCancelRelocation,
  useRelocations,
} from "./relocation-api";

/** The Move action. The platform decides who may use it and says so when it refuses. */
export function MoveButton({ team, issue }: { team: Team; issue?: Issue }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button variant="ghost" size="sm" data-move-open onClick={() => setOpen(true)}>
        <Trans>Move</Trans>
      </Button>
      {open && <MoveDialog team={team} issue={issue} onClose={() => setOpen(false)} />}
    </>
  );
}

/** One line under a team's or an issue's header: a move that has not ended, or the one that just ended with something left. */
export function MoveBanner({ team, issue }: { team: Team; issue?: Issue }) {
  const moves = useRelocations(issue ? { issue: issue.id } : { teamId: team.id });
  const targetName = useTargetName();
  const { t } = useLingui();
  const cancel = useCancelRelocation();
  const [open, setOpen] = useState(false);
  const newest = moves.data?.[0];
  if (!newest || (!isLive(newest) && !leftBehind(newest))) return null;
  const target = targetName({ worker: newest.target_worker_id, pool: newest.target_pool });
  const subject = issue ? issue.key : team.name;
  return (
    <div
      role="status"
      data-move-banner={newest.state}
      className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-border bg-muted/60 px-3 py-2 text-sm sm:px-5"
    >
      <span>
        {newest.state === "waiting_credential" ? (
          <Trans>
            {subject} is waiting to move to {target}.
          </Trans>
        ) : newest.state === "prefetching" ? (
          <Trans>
            {subject} is about to move to {target}. {target} is fetching the project's repositories.
          </Trans>
        ) : newest.state === "cutting" ? (
          <Trans>
            {subject} is moving to {target}. It is held for the cut-over.
          </Trans>
        ) : (
          <Trans>
            {subject} moved to {target}, and something was left behind.
          </Trans>
        )}
        {newest.state === "waiting_credential" && (
          <>
            {" "}
            {newest.detail} <AskLine askId={newest.ask_id} teamId={team.id} />
          </>
        )}
      </span>
      <Button
        variant="outline"
        size="sm"
        className="max-[760px]:min-h-11"
        onClick={() => setOpen(true)}
      >
        <Trans>Details</Trans>
      </Button>
      {(newest.state === "waiting_credential" || newest.state === "prefetching") && (
        <Button
          variant="outline"
          size="sm"
          className="max-[760px]:min-h-11"
          disabled={cancel.isPending}
          data-move-cancel
          onClick={() => cancel.mutate(newest.id)}
        >
          <Trans>Cancel the move</Trans>
        </Button>
      )}
      {cancel.isError && (
        <span role="alert" className="text-destructive">
          {cancel.error instanceof MoveError && cancel.error.message
            ? cancel.error.message
            : t`The move could not be cancelled.`}
        </span>
      )}
      {open && (
        <MoveDialog team={team} issue={issue} show={newest.id} onClose={() => setOpen(false)} />
      )}
    </div>
  );
}

/** The status line's sentence while the cut-over holds an issue: it clears by itself, so it offers no action. */
export function MovingSentence({ issue }: { issue: Issue }) {
  const moves = useRelocations({ issue: issue.id });
  const targetName = useTargetName();
  const live = moves.data?.find(isLive);
  const target = live
    ? targetName({ worker: live.target_worker_id, pool: live.target_pool })
    : undefined;
  return target ? (
    <Trans>Moving to {target}. The run stops at the end of its step and continues there.</Trans>
  ) : (
    <Trans>Moving to another worker. The run continues there.</Trans>
  );
}

/** Who moved an issue and when, from the newest move already loaded for the page. */
export function LastMove({
  issueId,
  teamId,
  className = "text-sm text-muted-foreground",
}: {
  issueId?: string;
  teamId?: string;
  className?: string;
}) {
  const moves = useRelocations(issueId ? { issue: issueId } : { teamId });
  const members = useMembers().data ?? [];
  const targetName = useTargetName();
  const done = moves.data?.find((move) => move.state === "done");
  if (!done?.finished_at) return null;
  const who = members.find((member) => member.id === done.requested_by_member_id)?.name;
  const target = targetName({ worker: done.target_worker_id, pool: done.target_pool });
  const when = new Date(done.finished_at).toLocaleString();
  return (
    <p className={className} data-last-move>
      {who ? (
        <Trans>
          Last move: to {target} by {who}, {when}.
        </Trans>
      ) : (
        <Trans>
          Last move: to {target}, {when}.
        </Trans>
      )}
    </p>
  );
}
