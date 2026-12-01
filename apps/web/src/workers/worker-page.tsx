import { Badge } from "@gremlet/ui/components/badge";
import { Button, buttonVariants } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { ArrowLeft, TriangleAlert } from "lucide-react";
import { useWorkers } from "../company/workspace/queries";
import { WorkerAccounts } from "./worker-accounts";
import { WORKER_ENROLLMENT_LABEL } from "./worker-labels";
import { WorkerIcon, WorkerOwnership, WorkerStatus } from "./worker-presentation";
import { WorkerRepositories } from "./worker-repositories";

export function WorkerPage({ workerId }: { workerId: string }) {
  const workers = useWorkers(15_000);
  const worker = workers.data?.find((entry) => entry.id === workerId);
  const { i18n } = useLingui();
  const date = new Intl.DateTimeFormat(i18n.locale, { dateStyle: "medium", timeStyle: "short" });
  const labels = Object.entries(worker?.labels ?? {}).filter(
    ([key]) => key !== WORKER_ENROLLMENT_LABEL,
  );

  return (
    <section className="mx-auto w-full max-w-5xl space-y-8 px-5 py-9 sm:px-9 sm:py-12 lg:px-12">
      <Link to="/workers" className={buttonVariants({ variant: "ghost", size: "sm" })}>
        <ArrowLeft aria-hidden className="rtl:rotate-180" />
        <Trans>Workers</Trans>
      </Link>
      {worker ? (
        <>
          <header className="flex flex-wrap items-center justify-between gap-4">
            <div className="flex min-w-0 items-center gap-3">
              <WorkerIcon worker={worker} />
              <div className="min-w-0">
                <h1 className="font-display text-4xl tracking-tight wrap-anywhere sm:text-5xl">
                  {worker.hostname}
                </h1>
                <p className="mt-1 text-sm text-muted-foreground">
                  <WorkerOwnership worker={worker} />
                </p>
              </div>
            </div>
            <WorkerStatus worker={worker} />
          </header>

          {worker.owner_member_id && (
            <div className="flex items-start gap-3 rounded-lg border bg-muted/40 p-4 text-sm">
              <TriangleAlert aria-hidden className="mt-0.5 size-4 shrink-0 text-status-needs-you" />
              <p>
                <Trans>
                  Only the owner’s runs are placed on this worker. Agents run as the owner’s
                  operating system user and aren’t confined to their workspaces.
                </Trans>
              </p>
            </div>
          )}

          <section className="space-y-3">
            <h2 className="font-display text-2xl tracking-tight">
              <Trans>Machine</Trans>
            </h2>
            <dl className="grid grid-cols-2 gap-3 sm:grid-cols-4 [&_dd]:mt-1 [&_dd]:font-medium [&_dd]:wrap-anywhere [&_dt]:text-xs [&_dt]:text-muted-foreground [&>div]:rounded-lg [&>div]:border [&>div]:bg-card [&>div]:p-4">
              <div>
                <dt>
                  <Trans>Operating system</Trans>
                </dt>
                <dd>
                  {worker.os} · {worker.arch}
                </dd>
              </div>
              <div>
                <dt>
                  <Trans>Worker version</Trans>
                </dt>
                <dd>{worker.worker_version ?? <Trans>Not reported</Trans>}</dd>
              </div>
              <div>
                <dt>
                  <Trans>Last seen</Trans>
                </dt>
                <dd>
                  {worker.last_seen_at ? (
                    <time dateTime={worker.last_seen_at}>
                      {date.format(new Date(worker.last_seen_at))}
                    </time>
                  ) : (
                    <Trans>Not reported</Trans>
                  )}
                </dd>
              </div>
              <div>
                <dt>
                  <Trans>Paired</Trans>
                </dt>
                <dd>
                  <time dateTime={worker.created_at}>
                    {date.format(new Date(worker.created_at))}
                  </time>
                </dd>
              </div>
            </dl>
            <p className="text-sm text-muted-foreground">
              <Trans>
                Hardware capacity, utilization, running issues, and installed harness versions
                aren’t reported here.
              </Trans>
            </p>
          </section>

          <WorkerAccounts worker={worker} />
          <WorkerRepositories workerId={worker.id} />

          <section className="space-y-3">
            <h2 className="font-display text-2xl tracking-tight">
              <Trans>Pool and labels</Trans>
            </h2>
            <dl className="divide-y rounded-lg border bg-card text-sm">
              <div className="grid grid-cols-[6rem_1fr] items-baseline gap-3 px-4 py-3">
                <dt className="text-muted-foreground">
                  <Trans>Pool</Trans>
                </dt>
                <dd className="font-medium wrap-anywhere">
                  {worker.pool ?? <Trans>No pool</Trans>}
                </dd>
              </div>
              <div className="grid grid-cols-[6rem_1fr] items-baseline gap-3 px-4 py-3">
                <dt className="text-muted-foreground">
                  <Trans>Labels</Trans>
                </dt>
                <dd className="min-w-0">
                  {labels.length ? (
                    <ul className="flex flex-wrap gap-1.5">
                      {labels.map(([key, value]) => (
                        <li key={key} className="min-w-0">
                          <Badge
                            variant="secondary"
                            className="h-auto max-w-full wrap-anywhere whitespace-normal"
                          >
                            {key}: {value}
                          </Badge>
                        </li>
                      ))}
                    </ul>
                  ) : (
                    <Trans>No labels</Trans>
                  )}
                </dd>
              </div>
            </dl>
            <p className="text-sm text-muted-foreground">
              <Trans>
                Workspace limits aren’t reported. Drain, rename, and revoke aren’t available here.
              </Trans>
            </p>
          </section>
        </>
      ) : (
        <div className="space-y-3">
          <h1 className="font-display text-4xl tracking-tight">
            <Trans>Worker</Trans>
          </h1>
          {workers.data ? (
            <p className="text-sm text-muted-foreground">
              <Trans>This worker isn’t in your organization’s worker list.</Trans>
            </p>
          ) : workers.isError ? (
            <div className="flex flex-wrap items-center gap-3">
              <p role="alert" className="text-sm text-muted-foreground">
                <Trans>Could not load this worker.</Trans>
              </p>
              <Button variant="outline" size="sm" onClick={() => void workers.refetch()}>
                <Trans>Try again</Trans>
              </Button>
            </div>
          ) : workers.isEnabled ? (
            <p role="status" className="text-sm text-muted-foreground">
              <Trans>Loading worker…</Trans>
            </p>
          ) : (
            <p className="text-sm text-muted-foreground">
              <Trans>Connect to an organization to view its workers.</Trans>
            </p>
          )}
        </div>
      )}
    </section>
  );
}
