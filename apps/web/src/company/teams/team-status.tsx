import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { useWorkers } from "../../issue-view/queries";
import { formatMetric, formatRunTime } from "../../usage/usage-model";
import { useBudgets } from "../../usage/usage-queries";
import { harnessNames, providerNames } from "../../workers/login-queries";
import type { Team } from "../queries";
import { blockedLabels } from "./blocked-reasons";
import { useTeamCredential, useTeamStatus } from "./team-status-queries";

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
      <CredentialChip team={team} />
    </section>
  );
}

function CredentialChip({ team }: { team: Team }) {
  const { t, i18n } = useLingui();
  const read = useTeamCredential(team.id);
  const data = read.data;
  if (!data) return null;
  const harness = harnessNames[data.harness];
  const worker = data.worker?.name ?? t`A worker`;
  const until =
    data.limited_until &&
    i18n.date(new Date(data.limited_until), { dateStyle: "medium", timeStyle: "short" });
  if (data.credential?.kind === "login") {
    const provider = providerNames[data.credential.provider] ?? data.credential.provider;
    return (
      <Link
        to="/workers/$workerId"
        params={{ workerId: data.worker?.id ?? "" }}
        className={chipClass}
        title={
          until
            ? t`The sign-in its next run would pay with. A run waits for it to free up at ${until}.`
            : t`The sign-in its next run would pay with, on ${worker}.`
        }
      >
        <Trans>Next run</Trans>
        {`: ${harness} · ${provider}`}
        {until && `, ${t`limited until ${until}`}`}
      </Link>
    );
  }
  if (data.credential?.kind === "organization_key") {
    const provider = providerNames[data.credential.provider] ?? data.credential.provider;
    return (
      <span className={chipClass} title={t`The organization key its next run would pay with.`}>
        <Trans>Next run</Trans>
        {`: ${harness} · ${provider}`}
        {": "}
        <Trans>Organization key</Trans>
      </span>
    );
  }
  return (
    <span
      className={chipClass}
      title={t`No credential would serve its next run. This is the reason the run would wait with.`}
    >
      <Trans>Next run waits</Trans>
      {`: ${data.blocked ? i18n._(blockedLabels[data.blocked]) : t`No credential`}`}
    </span>
  );
}
