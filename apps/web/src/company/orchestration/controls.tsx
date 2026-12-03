import type { components } from "@gremlet/api-client";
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
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Pause, Play, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import type { Issue } from "../../use-issue-list";
import { result, useCompany } from "../queries";

type Schemas = components["schemas"];
type Scope = "issue" | "team" | "project" | "organization";
type Run = Schemas["Run"];
type Action = { type: "pause" } | { type: "stop"; id: string } | { type: "resume"; id: string };

const scopeLabels = {
  issue: {
    pause: msg`Pause issue`,
    resume: msg`Resume issue`,
    description: msg`The active run is asked to stop. This issue starts no new runs until someone resumes it. The team can work on other issues after the run ends.`,
  },
  team: {
    pause: msg`Pause team`,
    resume: msg`Resume team`,
    description: msg`The active run is asked to stop. The queue stays in order and replies to waiting issues are kept. Nothing new starts for this team until someone resumes it.`,
  },
  project: {
    pause: msg`Pause project`,
    resume: msg`Resume project`,
    description: msg`Active runs across this project are asked to stop. Queues stay in order and replies to waiting issues are kept. No team in this project starts new work until someone resumes the project.`,
  },
  organization: {
    pause: msg`Pause all teams`,
    resume: msg`Resume all teams`,
    description: msg`Every active run in the organization is asked to stop. Queues stay in order and replies to waiting issues are kept. No team starts new work until someone resumes all teams.`,
  },
};

const holdLabels = {
  paused: msg`Paused`,
  stopped: msg`Stopped`,
  budget: msg`Held by a budget`,
  no_progress: msg`Held because runs made no progress`,
  moving: msg`Moving to another worker`,
};

const runLabels = {
  queued: msg`Run queued`,
  starting: msg`Run starting`,
  running: msg`Run running`,
  ending: msg`Run ending`,
  ended: msg`Run ended`,
};

const blockingLabels = {
  no_worker: msg`No eligible worker`,
  worker_offline: msg`Worker offline`,
  account_missing: msg`No signed-in account`,
  account_limited: msg`Account limit reached`,
  capacity: msg`Waiting for worker capacity`,
  disk_pressure: msg`Worker disk pressure`,
  workspace_limit: msg`Workspace limit reached`,
  checkout_busy: msg`Waiting for the shared checkout`,
  checkout_dirty: msg`Checkout has uncommitted changes`,
  checkout_unfinished: msg`Checkout has an unfinished git operation`,
  harness_missing: msg`No worker offers the team's harness`,
  host_runtime_shared: msg`Shared worker without containers · pair a personal worker`,
  container_runtime_missing: msg`No shared worker runs containers · pair a personal worker`,
  container_login_unsupported: msg`oh-my-pi needs an organization key in a container`,
  provider_key_missing: msg`The lead model’s provider needs an organization key`,
  provider_login_only: msg`The lead model’s provider works only with a worker’s login`,
  login_provider_mismatch: msg`A model’s provider is not the worker’s oh-my-pi login`,
  backoff: msg`Trying again after a failed start`,
  model_denied: msg`The organization denies the model`,
};

export function IssueRunControls({ issue }: { issue: Issue }) {
  const company = useCompany();
  const { t, i18n } = useLingui();
  const runs = useQuery({
    queryKey: company.key("orchestration", "run", issue.id),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/runs", {
          params: { header, query: { issue: issue.id, limit: 1 } },
          signal,
        }),
      );
      return items[0] ?? null;
    },
  });
  const run = runs.data;
  const ended = run?.state === "ended";
  const hasStop = run && !ended && run.state !== "ending" && !run.stop_reason;
  return (
    <section aria-label={t`Run controls`} className="mt-4 space-y-3 rounded-xl border bg-card p-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="space-y-1">
          <h2 className="font-medium">
            <Trans>Run controls</Trans>
          </h2>
          {runs.isError ? (
            <div className="flex flex-wrap items-center gap-2 text-sm">
              <p role="alert">
                <Trans>Could not load the current run.</Trans>
              </p>
              <Button variant="outline" size="sm" onClick={() => void runs.refetch()}>
                <Trans>Try again</Trans>
              </Button>
            </div>
          ) : (
            <p className="text-sm text-muted-foreground">
              {runs.isPending
                ? t`Loading current run…`
                : run
                  ? ended && run.outcome === "stopped"
                    ? t`Run stopped`
                    : i18n._(runLabels[run.state])
                  : t`No run has started.`}
              {!runs.isPending && run?.blocked_reason && run.state === "queued"
                ? ` · ${i18n._(blockingLabels[run.blocked_reason])}`
                : null}
            </p>
          )}
        </div>
        <PauseControls
          kind="issue"
          id={issue.id}
          name={issue.key}
          run={hasStop && !runs.isError ? run : undefined}
        />
      </div>
    </section>
  );
}

export function PauseControls({
  kind,
  id,
  name,
  run,
}: {
  kind: Scope;
  id: string;
  name: string;
  run?: Run;
}) {
  const { t, i18n } = useLingui();
  const company = useCompany();
  const cache = useQueryClient();
  const undoToast = useRef<string | number>(undefined);
  const trigger = useRef<HTMLElement>(null);
  const pauseButton = useRef<HTMLButtonElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const [dialog, setDialog] = useState<Action>();
  const params =
    kind === "organization"
      ? { organization: true }
      : kind === "issue"
        ? { issue: id }
        : kind === "team"
          ? { team_id: id }
          : { project_id: id };
  const holds = useQuery({
    queryKey: company.key("orchestration", "holds", kind, id),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const listing = result(
        await client.GET("/v1/holds", {
          params: { header, query: kind === "organization" ? { limit: 100 } : params },
          signal,
        }),
      );
      return listing.items.filter(
        (hold) =>
          hold.scope_type === kind &&
          (kind === "organization" || hold.scope_id === id) &&
          !hold.released_at,
      );
    },
  });
  const change = useMutation({
    mutationFn: async (action: Action) => {
      const { client, header } = company.request();
      switch (action.type) {
        case "pause":
          return result(await client.POST("/v1/holds", { params: { header }, body: params }));
        case "stop":
          return result(
            await client.POST("/v1/runs/{run_id}/stop", {
              params: { header, path: { run_id: action.id } },
              body: {},
            }),
          ).hold;
        case "resume":
          return result(
            await client.POST("/v1/holds/{hold_id}/release", {
              params: { header, path: { hold_id: action.id } },
              body: {},
            }),
          );
      }
    },
    onSettled: () => cache.invalidateQueries({ queryKey: company.key("orchestration") }),
  });

  useEffect(
    () => () => {
      if (undoToast.current !== undefined) toast.dismiss(undoToast.current);
    },
    [],
  );

  const resumable = holds.data?.find(({ reason }) => reason !== "budget" && reason !== "moving");
  const labels = scopeLabels[kind];
  const stop = dialog?.type === "stop";
  const everything = kind === "organization";
  const title = stop
    ? t`Stop run on ${name}?`
    : everything
      ? t`Pause all teams?`
      : t`Pause ${name}?`;

  function apply(action: Action) {
    if (change.isPending) return;
    change.mutate(action, {
      onSuccess(hold) {
        setDialog(undefined);
        if (undoToast.current !== undefined) toast.dismiss(undoToast.current);
        if (action.type === "pause") {
          undoToast.current = toast.success(everything ? t`All teams paused` : t`${name} paused`, {
            action: {
              label: t`Undo`,
              onClick: () => apply({ type: "resume", id: hold.id }),
            },
          });
        } else if (action.type === "resume") {
          toast.success(t`Hold released for ${name}`);
        }
      },
    });
  }

  if (!company.scope) return null;
  const errorText = t`Could not change the hold. Check the current state and try again.`;
  return (
    <div className="space-y-2">
      {holds.isError ? (
        <div className="flex flex-wrap items-center gap-2 text-sm">
          <p role="alert">
            <Trans>Could not load holds.</Trans>
          </p>
          <Button size="sm" variant="outline" onClick={() => void holds.refetch()}>
            <Trans>Try again</Trans>
          </Button>
        </div>
      ) : (
        <div className="flex flex-wrap gap-2">
          {run && (
            <Button
              size="sm"
              variant="destructive"
              disabled={change.isPending}
              onClick={(event) => {
                trigger.current = event.currentTarget;
                change.reset();
                setDialog({ type: "stop", id: run.id });
              }}
            >
              <Square aria-hidden /> <Trans>Stop run</Trans>
            </Button>
          )}
          {holds.data && (
            <Button
              ref={pauseButton}
              size="sm"
              variant="outline"
              disabled={change.isPending}
              onClick={(event) => {
                if (resumable) {
                  void apply({ type: "resume", id: resumable.id });
                } else {
                  trigger.current = event.currentTarget;
                  change.reset();
                  setDialog({ type: "pause" });
                }
              }}
            >
              {resumable ? <Play aria-hidden /> : <Pause aria-hidden />}
              {i18n._(resumable ? labels.resume : labels.pause)}
            </Button>
          )}
        </div>
      )}
      {holds.data && holds.data.length > 0 && (
        <ul aria-label={t`Active holds`} className="space-y-1 text-sm text-muted-foreground">
          {holds.data.map((hold) => (
            <li key={hold.id} className="wrap-anywhere">
              {i18n._(holdLabels[hold.reason])} · {i18n.date(new Date(hold.created_at))}
              {hold.note ? ` · ${hold.note}` : null}
            </li>
          ))}
        </ul>
      )}
      {change.isError && !dialog && (
        <p role="alert" className="text-sm text-destructive">
          {errorText}
        </p>
      )}
      <Dialog
        open={Boolean(dialog)}
        onOpenChange={(open) => {
          if (!open && !change.isPending) setDialog(undefined);
        }}
      >
        <DialogContent
          role="alertdialog"
          initialFocus={cancelButton}
          finalFocus={() => (trigger.current?.isConnected ? trigger.current : pauseButton.current)}
        >
          <DialogHeader>
            <DialogTitle>{title}</DialogTitle>
            <DialogDescription>
              {stop
                ? t`A run without a worker ends immediately. Otherwise, the worker is asked to stop. The team can take other work once this run ends, but this issue can’t start again until someone resumes it.`
                : i18n._(labels.description)}
            </DialogDescription>
          </DialogHeader>
          {change.isError && (
            <p role="alert" className="text-sm text-destructive">
              {errorText}
            </p>
          )}
          <DialogFooter>
            <DialogClose
              render={<Button ref={cancelButton} variant="outline" disabled={change.isPending} />}
            >
              <Trans>Cancel</Trans>
            </DialogClose>
            <Button
              variant={stop || everything ? "destructive" : "default"}
              disabled={change.isPending}
              onClick={() => {
                if (dialog) void apply(dialog);
              }}
            >
              {stop ? t`Stop run` : i18n._(labels.pause)}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
