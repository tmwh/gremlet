import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { useQueries } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { result, useCompany, useProjects } from "../company/queries";
import { formatBytes, formatDuration, repositoryLabel } from "../company/workspace/format";
import { fetchLabels } from "../company/workspace/policy-values";

export function WorkerRepositories({ workerId }: { workerId: string }) {
  const { i18n, t } = useLingui();
  const company = useCompany();
  const projects = useProjects();
  const withRepositories = (projects.data ?? []).filter((project) => project.repositories.length);
  const inventory = useQueries({
    queries: withRepositories.map((project) => ({
      queryKey: company.key("worker-repositories", project.id, workerId),
      enabled: Boolean(company.scope),
      retry: false,
      refetchInterval: 15_000,
      queryFn: async ({ signal }: { signal: AbortSignal }) => {
        const { client, header } = company.request();
        const { items } = result(
          await client.GET("/v1/projects/{project_id}/worker-repositories", {
            params: {
              header,
              path: { project_id: project.id },
              query: { worker_id: workerId },
            },
            signal,
          }),
        );
        return items.filter((repo) => repo.worker_id === workerId);
      },
    })),
  });
  const failed = inventory.filter((query) => query.isError);
  const projectsFailed = !projects.data && projects.isError;
  const loading = projects.isPending || inventory.some((query) => query.isPending);
  const anyCopies = inventory.some((query) => query.data?.length);
  const date = new Intl.DateTimeFormat(i18n.locale, { dateStyle: "medium", timeStyle: "short" });

  return (
    <section className="space-y-3">
      <h2 className="font-display text-2xl tracking-tight">
        <Trans>Repositories and disk</Trans>
      </h2>
      <p className="text-sm text-muted-foreground">
        <Trans>
          This shows reported repository copies for projects you can view. Sizes don’t include
          workspaces or show this machine’s disk budget.
        </Trans>
      </p>
      {(projectsFailed || failed.length > 0) && (
        <div className="flex flex-wrap items-center gap-3 rounded-lg border p-4 text-sm">
          <p role="alert">
            {projectsFailed ? (
              <Trans>Could not load projects for this worker.</Trans>
            ) : (
              <Trans>Could not load all repository reports for this worker.</Trans>
            )}
          </p>
          <Button
            variant="outline"
            size="sm"
            onClick={() => {
              if (projectsFailed) void projects.refetch();
              else for (const query of failed) void query.refetch();
            }}
          >
            <Trans>Try again</Trans>
          </Button>
        </div>
      )}
      {loading && (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading repository reports…</Trans>
        </p>
      )}
      {!loading && !projectsFailed && !failed.length && !anyCopies && (
        <p className="rounded-lg border p-4 text-sm text-muted-foreground">
          <Trans>This worker hasn’t reported a repository copy for any project you can view.</Trans>
        </p>
      )}
      {withRepositories.map((project, index) => {
        const repositories = inventory[index]?.data;
        if (!repositories?.length) return null;
        return (
          <div key={project.id} className="divide-y rounded-lg border bg-card">
            <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 px-4 py-3">
              <h3 className="font-semibold wrap-anywhere">{project.name}</h3>
              <Link
                to="/projects/$projectId"
                params={{ projectId: project.id }}
                search={{ tab: "workspace" }}
                aria-label={t`Open Workspace for ${project.name}`}
                className="rounded-sm text-sm text-link hover:underline focus-visible:outline-2 focus-visible:outline-ring"
              >
                <Trans>Project Workspace</Trans>
              </Link>
            </div>
            {repositories.map((repo) => (
              <div key={repo.repository_id} className="space-y-2 px-4 py-3 text-sm">
                <h4 className="font-medium wrap-anywhere">
                  {repositoryLabel(repo.remote_url, repo.repository_id)}
                </h4>
                <dl className="grid grid-cols-2 gap-3 sm:grid-cols-4 [&_dt]:text-xs [&_dt]:text-muted-foreground [&_dd]:mt-1">
                  <div>
                    <dt>
                      <Trans>What is fetched</Trans>
                    </dt>
                    <dd>
                      <Badge variant="secondary" className="h-auto whitespace-normal text-start">
                        {t(fetchLabels[repo.fetch])}
                      </Badge>
                    </dd>
                  </div>
                  <div>
                    <dt>
                      <Trans>Size on disk</Trans>
                    </dt>
                    <dd className="tabular-nums">{formatBytes(repo.size_bytes, i18n.locale)}</dd>
                  </div>
                  <div>
                    <dt>
                      <Trans>Last fetch</Trans>
                    </dt>
                    <dd className="tabular-nums">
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
                    <dt>
                      <Trans>First fetch duration</Trans>
                    </dt>
                    <dd className="tabular-nums">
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
        );
      })}
    </section>
  );
}
