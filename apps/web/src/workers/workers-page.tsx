import { Button } from "@gremlet/ui/components/button";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@gremlet/ui/components/table";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { Server } from "lucide-react";
import { useWorkers } from "../company/workspace/queries";
import { AddWorkerDialog } from "./add-worker-dialog";
import { WorkerIcon, WorkerOwnership, WorkerStatus } from "./worker-presentation";

export function WorkersPage() {
  const workers = useWorkers(15_000);
  const { t } = useLingui();

  return (
    <section
      aria-labelledby="workers-title"
      className="mx-auto w-full max-w-6xl space-y-6 px-5 py-9 sm:px-9 sm:py-12 lg:px-12"
    >
      <header className="flex flex-wrap items-end justify-between gap-4">
        <div className="space-y-3">
          <h1
            id="workers-title"
            className="font-display text-5xl tracking-tight max-[760px]:text-3xl"
          >
            <Trans>Workers</Trans>
          </h1>
          <p className="text-sm text-muted-foreground">
            <Trans>Manage the machines that run your agents.</Trans>
          </p>
        </div>
        {workers.isEnabled && <AddWorkerDialog />}
      </header>

      {workers.data?.length ? (
        <>
          <ul aria-label={t`Workers`} className="grid gap-2 min-[760px]:hidden">
            {workers.data.map((worker) => (
              <li key={worker.id}>
                <Link
                  to="/workers/$workerId"
                  params={{ workerId: worker.id }}
                  className="flex items-start gap-3 rounded-xl border bg-card p-4 outline-none hover:bg-accent/40 focus-visible:ring-2 focus-visible:ring-ring"
                >
                  <WorkerIcon worker={worker} />
                  <span className="grid min-w-0 flex-1 gap-1 wrap-anywhere">
                    <span className="flex flex-wrap items-center justify-between gap-2">
                      <span className="font-semibold">{worker.name}</span>
                      <WorkerStatus worker={worker} />
                    </span>
                    <span className="text-xs text-muted-foreground">
                      <WorkerOwnership worker={worker} />
                    </span>
                    <span className="text-xs text-muted-foreground">
                      {worker.name !== worker.hostname && `${worker.hostname} · `}
                      {worker.os} · {worker.arch}
                      {worker.worker_version && (
                        <>
                          {" · "}
                          <Trans>Worker {worker.worker_version}</Trans>
                        </>
                      )}
                    </span>
                    <span className="text-xs text-muted-foreground">
                      {worker.pool ? <Trans>Pool {worker.pool}</Trans> : <Trans>No pool</Trans>}
                    </span>
                  </span>
                </Link>
              </li>
            ))}
          </ul>
          <div className="rounded-xl border bg-card max-[760px]:hidden">
            <Table aria-label={t`Workers`}>
              <TableHeader>
                <TableRow>
                  <TableHead scope="col" className="ps-4">
                    <Trans>Worker</Trans>
                  </TableHead>
                  <TableHead scope="col">
                    <Trans>State</Trans>
                  </TableHead>
                  <TableHead scope="col" className="pe-4">
                    <Trans>Pool</Trans>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {workers.data.map((worker) => (
                  <TableRow key={worker.id}>
                    <TableCell className="ps-4 whitespace-normal">
                      <Link
                        to="/workers/$workerId"
                        params={{ workerId: worker.id }}
                        className="group/worker inline-flex items-center gap-3 rounded-sm focus-visible:outline-2 focus-visible:outline-ring"
                      >
                        <WorkerIcon worker={worker} />
                        <span className="grid max-w-60 gap-0.5 wrap-anywhere">
                          <span className="font-semibold group-hover/worker:underline">
                            {worker.name}
                          </span>
                          <span className="text-xs text-muted-foreground">
                            <WorkerOwnership worker={worker} />
                          </span>
                          <span className="text-xs text-muted-foreground">
                            {worker.name !== worker.hostname && `${worker.hostname} · `}
                            {worker.os} · {worker.arch}
                            {worker.worker_version && (
                              <>
                                {" · "}
                                <Trans>Worker {worker.worker_version}</Trans>
                              </>
                            )}
                          </span>
                        </span>
                      </Link>
                    </TableCell>
                    <TableCell>
                      <WorkerStatus worker={worker} />
                    </TableCell>
                    <TableCell className="max-w-40 pe-4 wrap-anywhere whitespace-normal text-muted-foreground">
                      {worker.pool ?? <Trans>No pool</Trans>}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </div>
          <p className="text-sm text-muted-foreground">
            <Trans>
              Workspace usage and installed harnesses aren’t reported in the worker list.
            </Trans>
          </p>
        </>
      ) : workers.data ? (
        <div className="grid justify-items-center gap-3 rounded-xl border bg-card px-5 py-16 text-center">
          <Server aria-hidden className="size-8 text-muted-foreground" />
          <h2 className="font-display text-3xl tracking-tight">
            <Trans>No workers connected</Trans>
          </h2>
          <p className="max-w-sm text-sm text-muted-foreground">
            <Trans>
              Pair this computer or another machine to give your agents somewhere to run.
            </Trans>
          </p>
        </div>
      ) : workers.isError ? (
        <div className="flex flex-wrap items-center gap-3">
          <p role="alert" className="text-sm text-muted-foreground">
            <Trans>Could not load workers.</Trans>
          </p>
          <Button variant="outline" size="sm" onClick={() => void workers.refetch()}>
            <Trans>Try again</Trans>
          </Button>
        </div>
      ) : workers.isEnabled ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading workers…</Trans>
        </p>
      ) : (
        <p className="text-sm text-muted-foreground">
          <Trans>Connect to an organization to view its workers.</Trans>
        </p>
      )}
    </section>
  );
}
