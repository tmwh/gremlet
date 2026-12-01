import type { components } from "@gremlet/api-client";
import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { Server } from "lucide-react";
import { formatBytes, formatDuration, repositoryLabel } from "./format";
import { fetchLabels } from "./policy-values";
import { useWorkerRepositories } from "./queries";

type Schemas = components["schemas"];

export function WorkerRepositories({
  projectId,
  workers,
}: {
  projectId: string;
  workers: Map<string, string>;
}) {
  const inventory = useWorkerRepositories(projectId);
  const { i18n, t } = useLingui();
  const groups = new Map<string, Schemas["WorkerRepository"][]>();
  for (const repo of inventory.data ?? []) {
    const group = groups.get(repo.worker_id);
    if (group) group.push(repo);
    else groups.set(repo.worker_id, [repo]);
  }
  const date = new Intl.DateTimeFormat(i18n.locale, { dateStyle: "medium", timeStyle: "short" });

  return (
    <section className="space-y-3">
      <h3 className="font-display text-xl tracking-tight">
        <Trans>On the workers now</Trans>
      </h3>
      <p className="text-sm text-muted-foreground">
        <Trans>
          Workers report the size of their repository copies. This doesn’t include disk used by
          workspaces or show who’s waiting for a checkout.
        </Trans>
      </p>
      {!inventory.data ? (
        inventory.isError ? (
          <div className="flex flex-wrap items-center gap-3 rounded-lg border p-4 text-sm">
            <p role="alert">
              <Trans>Could not load worker repositories.</Trans>
            </p>
            <Button variant="outline" size="sm" onClick={() => void inventory.refetch()}>
              <Trans>Try again</Trans>
            </Button>
          </div>
        ) : (
          <p role="status" className="text-sm text-muted-foreground">
            <Trans>Loading worker repositories…</Trans>
          </p>
        )
      ) : groups.size === 0 ? (
        <p className="rounded-lg border p-4 text-sm text-muted-foreground">
          <Trans>No workers have reported a copy of this project’s repositories.</Trans>
        </p>
      ) : (
        [...groups].map(([workerId, repositories]) => (
          <div key={workerId} className="divide-y rounded-lg border">
            <h4 className="flex items-center gap-2 px-4 py-3 text-sm font-semibold wrap-anywhere">
              <Server aria-hidden className="size-4 shrink-0 text-muted-foreground" />
              {workers.get(workerId) ?? workerId}
            </h4>
            {repositories.map((repo) => (
              <div className="space-y-2 px-4 py-3 text-sm" key={repo.repository_id}>
                <h5 className="font-medium wrap-anywhere">
                  {repositoryLabel(repo.remote_url, repo.repository_id)}
                </h5>
                <dl className="grid grid-cols-2 gap-3 sm:grid-cols-4">
                  <div>
                    <dt className="text-xs text-muted-foreground">
                      <Trans>What is fetched</Trans>
                    </dt>
                    <dd className="mt-1">
                      <Badge variant="secondary" className="h-auto whitespace-normal text-start">
                        {t(fetchLabels[repo.fetch])}
                      </Badge>
                    </dd>
                  </div>
                  <div>
                    <dt className="text-xs text-muted-foreground">
                      <Trans>Size on disk</Trans>
                    </dt>
                    <dd className="mt-1 tabular-nums">
                      {formatBytes(repo.size_bytes, i18n.locale)}
                    </dd>
                  </div>
                  <div>
                    <dt className="text-xs text-muted-foreground">
                      <Trans>Last fetch</Trans>
                    </dt>
                    <dd className="mt-1 tabular-nums">
                      {repo.last_fetch_at ? (
                        <time dateTime={repo.last_fetch_at}>
                          {date.format(new Date(repo.last_fetch_at))}
                        </time>
                      ) : (
                        <Trans>Not reported</Trans>
                      )}
                    </dd>
                  </div>
                  <div>
                    <dt className="text-xs text-muted-foreground">
                      <Trans>First fetch duration</Trans>
                    </dt>
                    <dd className="mt-1 tabular-nums">
                      {repo.clone_millis > 0 ? (
                        formatDuration(repo.clone_millis, i18n.locale)
                      ) : (
                        <Trans>Not reported</Trans>
                      )}
                    </dd>
                  </div>
                </dl>
              </div>
            ))}
          </div>
        ))
      )}
    </section>
  );
}
