import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { useWorkers } from "../../issue-view/queries";
import { formatMetric, formatRunTime } from "../../usage/usage-model";
import { useBudgets } from "../../usage/usage-queries";
import { harnessNames, providerNames } from "../../workers/login-queries";
import type { Team } from "../queries";
import { type TeamCredential, useTeamStatus } from "./team-status-queries";

const chipClass =
  "inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-xs outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring";

const periodWords = {
  day: "today",
  week: "this week",
  month: "this month",
  total: "in total",
} as const;

/**
 * The team header's facts (TEAM-8): the worker its runs landed on, what it used, and the
 * credential its last placed run used. The credential is named as that, because the limit that
 * decides the next run is not readable and a stale one would mislead. Each chip opens what it is
 * measured against: Usage and the worker's logins.
 */
export function TeamStatus({ team, pool }: { team: Team; pool: string }) {
  const { t } = useLingui();
  const status = useTeamStatus(team);
  const workers = useWorkers();
  const budgets = useBudgets();
  if (status.isError || workers.isError) {
    return (
      <p role="alert" className="mt-3 text-sm text-muted-foreground">
        <Trans>Couldn’t load where the team runs and what it used.</Trans>
      </p>
    );
  }
  const data = status.data;
  const worker = workers.data?.find((entry) => entry.id === data?.workerId);
  const budget = budgets.data?.find(
    (entry) =>
      entry.scope === "team" && entry.scope_id === team.id && entry.metric === "run_seconds",
  );
  const used = data?.usage?.duration_ms ?? 0;

  return (
    <section
      aria-label={t`Where the team runs`}
      className="mt-3 flex flex-wrap items-center gap-x-2 gap-y-2 text-xs"
    >
      <span className="text-muted-foreground">
        <Trans>Worker</Trans>
      </span>
      {data?.workerId ? (
        <Link
          to="/workers/$workerId"
          params={{ workerId: data.workerId }}
          className={chipClass}
          title={
            data.ranThere
              ? t`The worker of its latest run`
              : t`Its pinned worker. No run has reached it yet.`
          }
        >
          {worker?.name ?? t`A worker`}
        </Link>
      ) : (
        <span className={chipClass} title={t`No run has reached a worker yet.`}>
          {pool}
        </span>
      )}
      <Link to="/usage" className={chipClass}>
        {budget
          ? budget.held
            ? t`Budget used up`
            : t`${formatMetric("run_seconds", budget.used)} of ${formatMetric("run_seconds", budget.limit)} ${periodWords[budget.period]}`
          : used > 0
            ? t`${used < 60_000 ? t`<1 min` : formatRunTime(used)} this week`
            : t`Nothing used this week`}
      </Link>
      <CredentialChip credential={data?.credential ?? { kind: "none" }} />
    </section>
  );
}

function CredentialChip({ credential }: { credential: TeamCredential }) {
  const { t } = useLingui();
  if (credential.kind === "login") {
    const { login } = credential;
    return (
      <Link
        to="/workers/$workerId"
        params={{ workerId: login.worker_id }}
        className={chipClass}
        title={t`The credential its last placed run used. The next run's limit is not readable here.`}
      >
        <Trans>Last placed run</Trans>
        {": "}
        {t`${harnessNames[login.harness]} · ${providerNames[login.provider] ?? login.provider}`}
      </Link>
    );
  }
  return (
    <span className={chipClass}>
      {credential.kind === "key" ? (
        <>
          <Trans>Last placed run</Trans>
          {": "}
          <Trans>Organization key</Trans>
        </>
      ) : credential.kind === "hidden" ? (
        <Trans>Last placed run</Trans>
      ) : (
        <Trans>No run has used a credential yet</Trans>
      )}
    </span>
  );
}
