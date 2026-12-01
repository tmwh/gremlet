import { Badge } from "@gremlet/ui/components/badge";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";
import { repositoryLabel } from "./format";
import type { FetchShape, PolicySource, ResolvedWorkspacePolicy } from "./queries";

type WorkspaceMode = ResolvedWorkspacePolicy["mode"]["value"];

export const modeLabels = {
  worktree: msg`A worktree per issue`,
  clone: msg`A clone per issue, in a container`,
  shared: msg`One shared checkout`,
  existing: msg`A member’s existing checkout`,
} satisfies Record<WorkspaceMode, ReturnType<typeof msg>>;

export const fetchLabels = {
  full: msg`Everything`,
  blobless: msg`History without old file contents`,
  shallow: msg`Recent history only`,
} satisfies Record<FetchShape, ReturnType<typeof msg>>;

export const afterIssueLabels = {
  remove: msg`Remove its workspace`,
  keep_warm: msg`Keep the last workspaces warm`,
};

const sourceLabels = {
  project: msg`Project`,
  team: msg`Team`,
  worker: msg`Worker`,
  default: msg`Default`,
} satisfies Record<PolicySource, ReturnType<typeof msg>>;

export function PolicySourceBadge({ source }: { source: PolicySource }) {
  const { t } = useLingui();
  return <Badge variant="outline">{t(sourceLabels[source])}</Badge>;
}

function Value({
  label,
  source,
  children,
}: {
  label: ReactNode;
  source?: PolicySource;
  children: ReactNode;
}) {
  return (
    <div className="grid gap-1 px-4 py-2.5 sm:grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)] sm:gap-4">
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
        <div className="min-w-0 wrap-anywhere">{children}</div>
        {source && <PolicySourceBadge source={source} />}
      </dd>
    </div>
  );
}

export function PolicyValues({ resolved }: { resolved: ResolvedWorkspacePolicy }) {
  const { t, i18n } = useLingui();
  const {
    mode,
    repositories,
    max_workspaces: maxWorkspaces,
    disk_budget_bytes: diskBudget,
    after_issue: afterIssue,
    keep_warm: keepWarm,
    ignored_files: ignoredFiles,
    max_cold_wait_seconds: coldWait,
  } = resolved;
  return (
    <div className="grid gap-3 text-sm">
      <dl className="divide-y divide-border rounded-lg border border-border">
        <Value label={<Trans>Checkouts</Trans>} source={mode.source}>
          {t(modeLabels[mode.value])}
        </Value>
        <Value label={<Trans>Most workspaces</Trans>} source={maxWorkspaces.source}>
          {maxWorkspaces.value == null ? t`No limit` : i18n.number(maxWorkspaces.value)}
        </Value>
        <Value label={<Trans>Disk budget</Trans>} source={diskBudget.source}>
          {diskBudget.value == null
            ? t`No budget`
            : t`${i18n.number(diskBudget.value / 1_000_000_000, { maximumFractionDigits: 9 })} GB`}
        </Value>
        <Value label={<Trans>When an issue closes</Trans>} source={afterIssue.source}>
          {t(afterIssueLabels[afterIssue.value])}
        </Value>
        <Value label={<Trans>Workspaces to keep warm</Trans>} source={keepWarm.source}>
          {i18n.number(keepWarm.value)}
        </Value>
        {(mode.value === "shared" || mode.value === "existing") && (
          <Value label={<Trans>Build output between teams</Trans>} source={ignoredFiles.source}>
            {ignoredFiles.value === "keep" ? t`Keep` : t`Clean`}
          </Value>
        )}
        <Value
          label={<Trans>Wait for a worker that has the repository</Trans>}
          source={coldWait.source}
        >
          {t`${i18n.number(coldWait.value)} seconds`}
        </Value>
      </dl>
      {repositories.map((repository) => (
        <section className="rounded-lg border border-border" key={repository.repository_id}>
          <h4 className="wrap-anywhere border-b border-border px-4 py-2.5 font-medium">
            {repositoryLabel(repository.remote_url, repository.repository_id)}
          </h4>
          <dl className="divide-y divide-border">
            <Value label={<Trans>What is fetched</Trans>} source={repository.fetch.source}>
              {t(fetchLabels[repository.fetch.value])}
            </Value>
            {repository.fetch_depth != null && (
              <Value label={<Trans>Commits kept</Trans>} source={repository.fetch.source}>
                {i18n.number(repository.fetch_depth)}
              </Value>
            )}
            <Value
              label={<Trans>Paths</Trans>}
              source={repository.sparse_paths.length ? undefined : "default"}
            >
              {repository.sparse_paths.length === 0 ? (
                <Trans>The whole tree</Trans>
              ) : (
                <ul className="flex min-w-0 flex-wrap gap-2">
                  {repository.sparse_paths.map(({ path, source }) => (
                    <li
                      className="flex min-w-0 max-w-full items-center gap-2 rounded-lg bg-muted px-2 py-1"
                      key={path}
                    >
                      <code className="wrap-anywhere text-xs">{path}</code>
                      <PolicySourceBadge source={source} />
                    </li>
                  ))}
                </ul>
              )}
            </Value>
          </dl>
        </section>
      ))}
    </div>
  );
}
