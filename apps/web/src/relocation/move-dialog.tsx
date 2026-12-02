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
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import type { Team } from "../company/queries";
import { useWorkers } from "../issue-view/queries";
import type { Issue } from "../use-issue-list";
import {
  isLive,
  MoveError,
  type Relocation,
  type RelocationBlocker,
  type RelocationInput,
  type RelocationPlan,
  startsWithoutBlocking,
  useCancelRelocation,
  useRelocation,
  useRelocationAsk,
  useRelocationPlan,
  useStartRelocation,
  useTeamOpenIssues,
} from "./relocation-api";

const dialogClass = "max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-2xl [&>*]:min-w-0";
const phoneButton = "max-[760px]:min-h-11";
const selectClass =
  "h-8 w-full min-w-0 rounded-lg border border-input bg-transparent px-2.5 text-base outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 max-[760px]:min-h-11 md:text-sm";

type WorkerList = NonNullable<ReturnType<typeof useWorkers>["data"]>;

/** A worker's name, or the pool's, for the sentences of a move. */
export function useTargetName() {
  const workers = useWorkers().data ?? [];
  const { t } = useLingui();
  return (target: { worker?: string | null; pool?: string | null }) =>
    target.worker
      ? (workers.find((worker) => worker.id === target.worker)?.name ?? t`the worker`)
      : target.pool
        ? t`the pool ${target.pool}`
        : t`another worker`;
}

function useTime() {
  const { i18n } = useLingui();
  return (iso: string) => i18n.date(new Date(iso), { hour: "2-digit", minute: "2-digit" });
}

/** The platform's sentence for a refusal, or ours when it said nothing. */
function refusal(error: unknown, fallback: string) {
  return error instanceof MoveError && error.message ? error.message : fallback;
}

/** A button for the one action that clears a blocking cause, where the web app has a place for it. */
function BlockerAction({ blocker, workerId }: { blocker: RelocationBlocker; workerId?: string }) {
  if (blocker.may_act) {
    if (blocker.action?.startsWith("worker_login.") && workerId)
      return (
        <Link
          to="/workers/$workerId"
          params={{ workerId }}
          className="inline-flex min-h-11 items-center text-sm text-link underline-offset-4 hover:underline sm:min-h-0"
        >
          <Trans>Sign in on that worker</Trans>
        </Link>
      );
    if (blocker.action === "organization_key.set")
      return (
        <Link
          to="/settings/api-keys"
          className="inline-flex min-h-11 items-center text-sm text-link underline-offset-4 hover:underline sm:min-h-0"
        >
          <Trans>Set the organization's key</Trans>
        </Link>
      );
  } else if (blocker.actors) {
    return (
      <span className="text-xs text-muted-foreground">
        <Trans>{blocker.actors} can clear it.</Trans>
      </span>
    );
  }
  if (blocker.issue_id)
    return (
      <Link
        to="/issues"
        search={{ issue: blocker.issue_id }}
        className="inline-flex min-h-11 items-center text-sm text-link underline-offset-4 hover:underline sm:min-h-0"
      >
        <Trans>Open the issue</Trans>
      </Link>
    );
  return null;
}

function choicesOf(workers: WorkerList) {
  const live = workers.filter((worker) => worker.status !== "revoked");
  const pools = [...new Set(live.flatMap((worker) => (worker.pool ? [worker.pool] : [])))];
  return { live, pools };
}

export function MoveDialog({
  team,
  issue,
  show,
  onClose,
}: {
  team: Team;
  issue?: Issue;
  /** Open on a move that already started. */
  show?: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const [started, setStarted] = useState(show);
  const subject = issue ? issue.key : team.name;
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className={dialogClass} data-move-dialog>
        {started ? (
          <Progress id={started} subject={subject} teamId={team.id} onClose={onClose} />
        ) : (
          <Choose
            team={team}
            issue={issue}
            subject={subject}
            onStarted={(move) => setStarted(move.id)}
            label={t`Move ${subject} to another worker`}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}

function Choose({
  team,
  issue,
  subject,
  label,
  onStarted,
}: {
  team: Team;
  issue?: Issue;
  subject: string;
  label: string;
  onStarted: (move: Relocation) => void;
}) {
  const { t } = useLingui();
  const workers = useWorkers();
  const time = useTime();
  const start = useStartRelocation();
  const [choice, setChoice] = useState("");
  const { live, pools } = choicesOf(workers.data ?? []);
  const input: RelocationInput | undefined = choice
    ? {
        ...(issue ? { issue: issue.id } : { team_id: team.id }),
        ...(choice.startsWith("worker:")
          ? { target_worker_id: choice.slice("worker:".length) }
          : { target_pool: choice.slice("pool:".length) }),
      }
    : undefined;
  const plan = useRelocationPlan(input);
  const issues = useTeamOpenIssues(team.id, !issue && Boolean(plan.data));
  const targetWorker = input?.target_worker_id ?? undefined;
  const targetName = choice.startsWith("worker:")
    ? (live.find((worker) => worker.id === targetWorker)?.name ?? t`the worker`)
    : t`the pool ${choice.slice("pool:".length)}`;
  const sources = [
    ...new Set(
      (plan.data?.issues ?? []).flatMap((entry) =>
        entry.source_worker_id ? [entry.source_worker_id] : [],
      ),
    ),
  ];
  const sourceName = (id: string) => workers.data?.find((worker) => worker.id === id)?.name ?? id;
  const nameOf = (id: string) => {
    const known = issue?.id === id ? issue : issues.data?.find((entry) => entry.id === id);
    return known ? `${known.key} · ${known.title}` : id;
  };
  const blocked = plan.data ? plan.data.blocking.length : 0;
  const canStart = Boolean(plan.data && startsWithoutBlocking(plan.data));
  const waits = Boolean(plan.data && plan.data.blocking.length > 0 && canStart);
  const count = plan.data?.issues.length ?? 0;

  return (
    <>
      <DialogHeader>
        <DialogTitle className="wrap-anywhere">{label}</DialogTitle>
        {sources.length > 0 && (
          <DialogDescription>
            <Trans>Now on {sources.map(sourceName).join(", ")}</Trans>
          </DialogDescription>
        )}
      </DialogHeader>
      <div className="grid gap-4 text-sm [&>*]:min-w-0">
        <div className="grid gap-1.5">
          <label htmlFor="move-target" className="font-medium">
            <Trans>Move to</Trans>
          </label>
          <select
            id="move-target"
            value={choice}
            onChange={(event) => {
              start.reset();
              setChoice(event.target.value);
            }}
            className={selectClass}
          >
            <option value="">{t`Choose a worker or a pool`}</option>
            <optgroup label={t`Workers`}>
              {live.map((worker) => (
                <option key={worker.id} value={`worker:${worker.id}`}>
                  {worker.name} · {worker.owner_member_id ? t`personal computer` : t`shared server`}
                  {worker.container_runtime ? ` · ${t`containers`}` : ""}
                  {worker.status === "offline" ? ` · ${t`offline`}` : ""}
                </option>
              ))}
            </optgroup>
            {pools.length > 0 && (
              <optgroup label={t`Pools`}>
                {pools.map((pool) => (
                  <option key={pool} value={`pool:${pool}`}>
                    {pool}
                  </option>
                ))}
              </optgroup>
            )}
          </select>
        </div>
        {!choice && (
          <p className="text-muted-foreground">
            <Trans>Choose a worker or a pool. Nothing changes until you start the move.</Trans>
          </p>
        )}
        {choice && plan.isPending && (
          <p role="status" className="text-muted-foreground">
            <Trans>Checking {targetName}…</Trans>
          </p>
        )}
        {choice && plan.isError && (
          <div className="flex flex-wrap items-center gap-3">
            <p role="alert">
              <Trans>The check did not finish. Nothing was changed.</Trans>
            </p>
            <Button
              variant="outline"
              size="sm"
              className={phoneButton}
              onClick={() => void plan.refetch()}
            >
              <Trans>Check again</Trans>
            </Button>
          </div>
        )}
        {plan.data && (
          <PlanView
            plan={plan.data}
            subject={subject}
            targetName={targetName}
            targetWorker={targetWorker}
            sourceName={sourceName}
            nameOf={nameOf}
            time={time}
            canStart={canStart}
            waits={waits}
            blocked={blocked}
          />
        )}
        {start.isError && (
          <p role="alert" className="text-destructive">
            {refusal(start.error, t`The move did not start. Nothing was changed.`)}
          </p>
        )}
      </div>
      <DialogFooter>
        <DialogClose render={<Button variant="outline" className={phoneButton} />}>
          <Trans>Cancel</Trans>
        </DialogClose>
        <Button
          className={`${phoneButton} h-auto min-h-8 whitespace-normal`}
          disabled={!input || !canStart || start.isPending}
          onClick={() => input && start.mutate(input, { onSuccess: onStarted })}
        >
          {waits ? (
            <Trans>Move once this is cleared</Trans>
          ) : issue ? (
            <Trans>Move {issue.key}</Trans>
          ) : (
            <Trans>
              Move {team.name} and its{" "}
              <Plural value={count} one="# open issue" other="# open issues" />
            </Trans>
          )}
        </Button>
      </DialogFooter>
    </>
  );
}

function PlanView({
  plan,
  subject,
  targetName,
  targetWorker,
  sourceName,
  nameOf,
  time,
  canStart,
  waits,
  blocked,
}: {
  plan: RelocationPlan;
  subject: string;
  targetName: string;
  targetWorker?: string;
  sourceName: (id: string) => string;
  nameOf: (id: string) => string;
  time: (iso: string) => string;
  canStart: boolean;
  waits: boolean;
  blocked: number;
}) {
  const { t } = useLingui();
  const away = plan.issues.filter((entry) => !entry.source_online && entry.source_worker_id);
  return (
    <>
      {plan.blocking.length > 0 && (
        <section aria-label={t`Before it can move`} className="grid gap-2" data-move-blocking>
          <h3 className="font-medium">
            <Trans>Before it can move</Trans>
          </h3>
          <ul className="grid gap-2">
            {plan.blocking.map((blocker, index) => (
              <li
                // biome-ignore lint/suspicious/noArrayIndexKey: the platform gives a cause one place in the list
                key={`${blocker.cause}-${blocker.issue_id ?? ""}-${index}`}
                data-cause={blocker.cause}
                className="grid gap-1 rounded-lg border p-3"
              >
                <p>{blocker.text}</p>
                <BlockerAction blocker={blocker} workerId={targetWorker} />
              </li>
            ))}
          </ul>
        </section>
      )}
      {away.length > 0 && (
        <p role="note" className="rounded-lg border bg-muted/60 p-3" data-move-offline>
          <Trans>
            {sourceName(away[0]?.source_worker_id ?? "")} is offline. The move uses what the
            platform last saved, shown for each issue. Work there after that is not moved.
          </Trans>
        </p>
      )}
      <section aria-label={t`What happens to each issue`} className="grid gap-2">
        <h3 className="font-medium">
          <Trans>What happens to each issue</Trans>
        </h3>
        <ul className="grid gap-2">
          {plan.issues.map((entry) => (
            <li
              key={entry.issue_id}
              data-move-issue={entry.issue_id}
              className="grid gap-0.5 rounded-lg border p-3"
            >
              <p className="font-medium wrap-anywhere">{nameOf(entry.issue_id)}</p>
              <p className="text-muted-foreground">
                {entry.run_id ? (
                  <Trans>
                    Running. Its run stops at the next step and continues on {targetName}.
                  </Trans>
                ) : (
                  <Trans>
                    Not running. Its workspace is restored on {targetName} at its next run.
                  </Trans>
                )}
              </p>
              <p className="text-muted-foreground">
                {entry.session === "resume" ? (
                  <Trans>Continues in the same session.</Trans>
                ) : (
                  <Trans>Starts a new session.</Trans>
                )}
              </p>
              {entry.checkpoint && (
                <p className="text-muted-foreground">
                  <Trans>Saved {time(entry.checkpoint.taken_at)}</Trans>
                  {entry.checkpoint.skipped.length > 0 && (
                    <>
                      {" · "}
                      <Plural
                        value={entry.checkpoint.skipped.length}
                        one="# file stays behind"
                        other="# files stay behind"
                      />
                      {": "}
                      <span className="wrap-anywhere">{entry.checkpoint.skipped.join(", ")}</span>
                    </>
                  )}
                </p>
              )}
              {entry.notice && <p className="wrap-anywhere">{entry.notice}</p>}
            </li>
          ))}
        </ul>
      </section>
      {plan.repositories && !plan.repositories.current && (
        <p role="note" className="text-muted-foreground">
          <Trans>
            {targetName} does not have all of the project's repositories yet. It fetches them first,
            and {subject} keeps running where it is until it is ready.
          </Trans>
        </p>
      )}
      <dl className="grid gap-2">
        <div>
          <dt className="font-medium">
            <Trans>Travels</Trans>
          </dt>
          <dd className="text-muted-foreground">{plan.travels}</dd>
        </div>
        <div>
          <dt className="font-medium">
            <Trans>Stays behind</Trans>
          </dt>
          <dd className="text-muted-foreground">{plan.stays}</dd>
        </div>
        <div>
          <dt className="font-medium">
            <Trans>Not on a worker</Trans>
          </dt>
          <dd className="text-muted-foreground">
            <Trans>
              The session, the roster, the rules and the memory are kept by the platform, so they
              are there on any worker. A login never travels: runs on {targetName} use its own login
              or the organization's key.
            </Trans>
          </dd>
        </div>
        <div>
          <dt className="font-medium">
            <Trans>While it moves</Trans>
          </dt>
          <dd className="text-muted-foreground">
            <Trans>
              {subject} is held only for the cut-over, while each workspace is saved. Until then it
              keeps running where it is.
            </Trans>
          </dd>
        </div>
      </dl>
      {waits && (
        <p role="status" data-move-waits>
          <Trans>
            The move waits for this. {subject} keeps running where it is until {targetName} has a
            credential, and then moves by itself.
          </Trans>
        </p>
      )}
      {!canStart && (
        <p role="status" data-move-refused>
          <Plural
            value={blocked}
            one="# thing stands in the way."
            other="# things stand in the way."
          />
        </p>
      )}
    </>
  );
}

/** Where the ask for a credential is: a link to the issue that carries it, with no name and no time. */
export function AskLine({ askId, teamId }: { askId?: string | null; teamId: string }) {
  const { t } = useLingui();
  const ask = useRelocationAsk(askId);
  const issues = useTeamOpenIssues(teamId, Boolean(ask.data));
  if (!ask.data) return null;
  const issueId = ask.data.issue_id;
  const key = issues.data?.find((entry) => entry.id === issueId)?.key;
  return (
    <Trans>
      The ask is on{" "}
      <Link
        to="/issues"
        search={{ issue: key ?? issueId }}
        className="text-link underline-offset-4 hover:underline"
        data-ask-link
      >
        {key ?? t`its issue`}
      </Link>
      .
    </Trans>
  );
}

function Progress({
  id,
  subject,
  teamId,
  onClose,
}: {
  id: string;
  subject: string;
  teamId: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const move = useRelocation(id);
  const cancel = useCancelRelocation();
  const targetName = useTargetName();
  const time = useTime();
  const workers = useWorkers().data ?? [];
  const issues = useTeamOpenIssues(teamId, true);
  const data = move.data;
  const target = data ? targetName({ worker: data.target_worker_id, pool: data.target_pool }) : "";
  const nameOf = (issueId: string) => {
    const known = issues.data?.find((entry) => entry.id === issueId);
    return known ? `${known.key} · ${known.title}` : issueId;
  };
  const workerName = (workerId?: string | null) =>
    workerId ? (workers.find((worker) => worker.id === workerId)?.name ?? workerId) : "";

  if (move.isError)
    return (
      <>
        <DialogHeader>
          <DialogTitle className="wrap-anywhere">
            <Trans>Moving {subject}</Trans>
          </DialogTitle>
        </DialogHeader>
        <p role="alert" className="text-sm">
          <Trans>Could not read the move.</Trans>
        </p>
        <DialogFooter>
          <Button variant="outline" className={phoneButton} onClick={() => void move.refetch()}>
            <Trans>Check again</Trans>
          </Button>
          <Button className={phoneButton} onClick={onClose}>
            <Trans>Close</Trans>
          </Button>
        </DialogFooter>
      </>
    );
  if (!data)
    return (
      <>
        <DialogHeader>
          <DialogTitle className="wrap-anywhere">
            <Trans>Moving {subject}</Trans>
          </DialogTitle>
        </DialogHeader>
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading…</Trans>
        </p>
      </>
    );

  const steps = [
    { state: "waiting_credential", label: t`A credential on ${target}` },
    { state: "prefetching", label: t`Repositories on ${target}` },
    { state: "cutting", label: t`Cut-over` },
  ] as const;
  const order = ["waiting_credential", "prefetching", "cutting", "done"];
  const at = order.indexOf(data.state);
  const cancellable = data.state === "waiting_credential" || data.state === "prefetching";

  return (
    <>
      <DialogHeader>
        <DialogTitle className="wrap-anywhere">
          <Trans>
            Moving {subject} to {target}
          </Trans>
        </DialogTitle>
      </DialogHeader>
      <div className="grid gap-4 text-sm [&>*]:min-w-0" data-move-state={data.state}>
        <ol className="grid gap-1.5">
          {steps.map((step, index) => (
            <li
              key={step.state}
              data-step={step.state}
              data-step-status={
                data.state === step.state
                  ? "working"
                  : data.state === "done" || (at > index && at !== -1)
                    ? "done"
                    : "later"
              }
              className={data.state === step.state ? "font-medium" : "text-muted-foreground"}
            >
              {data.state === step.state ? "› " : data.state === "done" || at > index ? "✓ " : "· "}
              {step.label}
            </li>
          ))}
        </ol>
        {data.state === "waiting_credential" && (
          <p>
            {data.detail ? `${data.detail} ` : ""}
            <Trans>{subject} keeps running where it is.</Trans>{" "}
            <AskLine askId={data.ask_id} teamId={teamId} />
          </p>
        )}
        {data.state === "prefetching" && (
          <p>
            <Trans>
              {target} is fetching the project's repositories. {subject} keeps running where it is
              until {target} is ready.
            </Trans>
          </p>
        )}
        {data.state === "cutting" && (
          <p>
            <Trans>{subject} is held while each issue's workspace is saved.</Trans>
          </p>
        )}
        {data.state === "done" && (
          <p>
            <Trans>
              {subject} runs on {target}
              {data.finished_at ? ` since ${time(data.finished_at)}` : ""}.
            </Trans>
          </p>
        )}
        {data.state === "failed" && (
          <p role="alert">
            <Trans>The move did not happen. {subject} still runs where it did.</Trans>
            {data.detail ? ` ${data.detail}` : ""}
          </p>
        )}
        {data.state === "cancelled" && (
          <p>
            <Trans>You cancelled the move. Nothing was moved.</Trans>
          </p>
        )}
        {data.missing && (
          <p role="note" className="rounded-lg border bg-muted/60 p-3">
            <Trans>A worker was offline, so the move used what was last saved.</Trans>{" "}
            {data.missing}
          </p>
        )}
        {data.issues.length > 0 && (
          <ul className="grid gap-2">
            {data.issues.map((entry) => (
              <li
                key={entry.issue_id}
                data-move-issue={entry.issue_id}
                data-issue-state={entry.state}
                className="grid gap-0.5 rounded-lg border p-3"
              >
                <p className="font-medium wrap-anywhere">{nameOf(entry.issue_id)}</p>
                <p className="text-muted-foreground">
                  {entry.state === "pending" && <Trans>Waiting</Trans>}
                  {entry.state === "checkpointed" && <Trans>Saved</Trans>}
                  {entry.state === "moved" &&
                    (entry.restored_at ? (
                      <Trans>
                        Restored on {target} at {time(entry.restored_at)}
                      </Trans>
                    ) : (
                      <Trans>Moved. It restores on {target} at its next run.</Trans>
                    ))}
                  {entry.state === "failed" && (
                    <Trans>Did not move: {entry.detail ?? t`no reason was given`}</Trans>
                  )}
                </p>
                {entry.source_worker_id && entry.source_copy !== "none" && (
                  <p className="text-xs text-muted-foreground">
                    {entry.source_copy === "kept" && entry.source_kept_until && (
                      <Trans>
                        {workerName(entry.source_worker_id)} keeps its copy until{" "}
                        {time(entry.source_kept_until)} at the latest.
                      </Trans>
                    )}
                    {entry.source_copy === "kept" && !entry.source_kept_until && (
                      <Trans>{workerName(entry.source_worker_id)} still keeps its copy.</Trans>
                    )}
                    {entry.source_copy === "released" && (
                      <Trans>{workerName(entry.source_worker_id)} has released its copy.</Trans>
                    )}
                    {entry.source_copy === "handed_over" && (
                      <Trans>
                        {workerName(entry.source_worker_id)} handed its copy over to the issue's own
                        cleanup.
                      </Trans>
                    )}
                  </p>
                )}
                {entry.source_newer && entry.source_worker_id && (
                  <p className="text-xs">
                    <Trans>
                      Newer work may still be on {workerName(entry.source_worker_id)}. It keeps its
                      copy until{" "}
                      {entry.source_kept_until
                        ? time(entry.source_kept_until)
                        : "the retention ends"}
                      .
                    </Trans>
                  </p>
                )}
              </li>
            ))}
          </ul>
        )}
        {data.state === "cutting" && (
          <p className="text-muted-foreground">
            <Trans>It cannot be cancelled now: the cut-over has begun.</Trans>
          </p>
        )}
        {cancel.isError && (
          <p role="alert" className="text-destructive">
            {refusal(cancel.error, t`The move could not be cancelled.`)}
          </p>
        )}
        {isLive(data) && (
          <p className="text-muted-foreground">
            <Trans>You can close this. The move goes on, and the page shows it.</Trans>
          </p>
        )}
      </div>
      <DialogFooter>
        {cancellable && (
          <Button
            variant="outline"
            className={phoneButton}
            disabled={cancel.isPending}
            onClick={() => cancel.mutate(id)}
          >
            <Trans>Cancel the move</Trans>
          </Button>
        )}
        <Button className={phoneButton} onClick={onClose}>
          <Trans>Close</Trans>
        </Button>
      </DialogFooter>
    </>
  );
}
