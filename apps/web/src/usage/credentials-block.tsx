import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { useContext } from "react";
import { ApiSessionContext } from "../api-session";
import { result, useCompany } from "../company/queries";
import { useWorkers } from "../issue-view/queries";
import {
  harnessNames,
  type OrganizationKey,
  providerNames,
  useAllWorkerLogins,
  useOrganizationKeys,
  type WorkerLogin,
} from "../workers/login-queries";
import { costOf, formatCost, formatRunTime, formatTokens, tokensOf } from "./usage-model";
import { type UsageSum, useUsage } from "./usage-queries";

type Window = WorkerLogin["limits"][number];

function useWindowName() {
  const { t } = useLingui();
  const names: Record<string, string> = {
    five_hour: t`Five hours`,
    weekly: t`Weekly`,
    turn: t`At its limit`,
  };
  return (window: string) => names[window] ?? window.replaceAll("_", " ");
}

function LimitBar({ limit }: { limit: Window }) {
  const { t, i18n } = useLingui();
  const windowName = useWindowName();
  const name = windowName(limit.window);
  const share =
    limit.used_fraction === null || limit.used_fraction === undefined
      ? null
      : Math.round(Math.min(1, Math.max(0, limit.used_fraction)) * 100);
  const when = (iso: string) =>
    i18n.date(new Date(iso), { dateStyle: "medium", timeStyle: "short" });
  return (
    <li className="grid gap-1" data-limit-window={limit.window}>
      <span className="flex flex-wrap items-baseline justify-between gap-2 text-xs">
        <span className="font-medium">{name}</span>
        <span className="text-muted-foreground">
          {share === null ? t`No figure reported` : t`${share}% used`}
          {limit.resets_at ? t` · resets ${when(limit.resets_at)}` : ""}
        </span>
      </span>
      {share !== null && (
        <div
          role="progressbar"
          aria-label={name}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={share}
          className="h-1.5 w-full overflow-hidden rounded-full bg-muted"
        >
          <div
            className={`h-full ${share >= 100 ? "bg-status-failed" : "bg-primary"}`}
            style={{ width: `${share}%` }}
          />
        </div>
      )}
      {limit.limited_until && (
        <span className="text-xs text-status-failed">
          <Trans>At its limit until {when(limit.limited_until)}.</Trans>
        </span>
      )}
    </li>
  );
}

function CredentialRow({
  sum,
  name,
  limits,
}: {
  sum: UsageSum;
  name: string;
  limits: Window[] | null;
}) {
  return (
    <li className="grid gap-2 rounded-xl border p-3" data-credential={sum.key ?? ""}>
      <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
        <p className="font-medium wrap-anywhere">{name}</p>
        <p className="text-xs text-muted-foreground tabular-nums">
          {formatRunTime(sum.duration_ms)} · {formatTokens(tokensOf(sum))} ·{" "}
          {formatCost(costOf(sum))}
        </p>
      </div>
      {limits === null ? (
        <p className="text-xs text-muted-foreground">
          <Trans>No limit reported</Trans>
        </p>
      ) : limits.length === 0 ? (
        <p className="text-xs text-muted-foreground" data-no-limit>
          <Trans>No limit reported</Trans>
        </p>
      ) : (
        <ul className="grid gap-2">
          {limits.map((limit) => (
            <LimitBar key={limit.window} limit={limit} />
          ))}
        </ul>
      )}
    </li>
  );
}

/** Usage → Credentials: each worker login and organization key that paid in the period, with the limits as last seen. */
export function CredentialsBlock({ from }: { from: string }) {
  const { t } = useLingui();
  const company = useCompany();
  const session = useContext(ApiSessionContext);
  const admin = company.role === "owner" || company.role === "admin";
  const usage = useUsage("account", from);
  const workers = useWorkers();
  const keys = useOrganizationKeys(admin);
  const allLogins = useAllWorkerLogins(admin);
  const ownWorkerIds = (workers.data ?? [])
    .filter((worker) => worker.owner_member_id === session?.memberId)
    .map((worker) => worker.id);
  const ownLogins = useQuery({
    queryKey: company.key("worker-logins", "own", ownWorkerIds),
    enabled: Boolean(company.scope) && !admin && Boolean(workers.data),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const pages = await Promise.all(
        ownWorkerIds.map(
          async (workerId) =>
            result(
              await client.GET("/v1/workers/logins", {
                params: { header, query: { worker_id: workerId } },
                signal,
                cache: "no-store",
              }),
            ).items,
        ),
      );
      return pages.flat();
    },
  });
  const logins = admin ? allLogins : ownLogins;
  const failed = usage.isError || logins.isError || workers.isError || (admin && keys.isError);
  const ready = usage.data && logins.data && workers.data && (!admin || keys.data);
  const ownWorkers = new Set(ownWorkerIds);
  const workerName = (id: string) => workers.data?.find((worker) => worker.id === id)?.name;
  const loginName = (login: WorkerLogin) =>
    t`${harnessNames[login.harness]} · ${providerNames[login.provider] ?? login.provider} on ${workerName(login.worker_id) ?? t`a worker`}`;
  const keyName = (key: OrganizationKey) =>
    t`${providerNames[key.provider] ?? key.provider} key for ${harnessNames[key.harness]}`;

  const rows = (usage.data ?? []).flatMap((sum) => {
    const id = sum.key ?? "";
    const login = logins.data?.find((entry) => entry.id === id);
    const key = keys.data?.find((entry) => entry.id === id);
    if (login) {
      if (!admin && !ownWorkers.has(login.worker_id)) return [];
      return [<CredentialRow key={id} sum={sum} name={loginName(login)} limits={login.limits} />];
    }
    if (!admin) return [];
    if (key) return [<CredentialRow key={id} sum={sum} name={keyName(key)} limits={null} />];
    if (!id) return [];
    return [<CredentialRow key={id} sum={sum} name={t`A removed login`} limits={null} />];
  });

  return (
    <section aria-label={t`Credentials`} className="space-y-2" data-usage-credentials>
      <h2 className="text-lg font-semibold">
        <Trans>Credentials</Trans>
      </h2>
      <p className="text-sm text-muted-foreground">
        {admin ? (
          <Trans>The worker logins and organization keys that paid for runs in this period.</Trans>
        ) : (
          <Trans>The logins of your own workers that paid for runs in this period.</Trans>
        )}
      </p>
      {failed ? (
        <p role="alert" className="text-sm text-muted-foreground">
          <Trans>Could not load this.</Trans>
        </p>
      ) : !ready ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading…</Trans>
        </p>
      ) : rows.length === 0 ? (
        <p className="text-sm text-muted-foreground" data-credentials-empty>
          <Trans>No credential paid for a run in this period.</Trans>
        </p>
      ) : (
        <ul className="grid gap-2">{rows}</ul>
      )}
      <p className="text-xs text-muted-foreground">
        <Trans>
          Limits are what the harness last reported. An account used outside Gremlet moves without
          Gremlet seeing it.
        </Trans>
      </p>
    </section>
  );
}
