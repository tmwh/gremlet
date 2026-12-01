import { Badge } from "@gremlet/ui/components/badge";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { TriangleAlert } from "lucide-react";
import type { ReactNode } from "react";
import { useMembers } from "../../issue-view/queries";
import { useTeam } from "../queries";
import { PreviewTree } from "../templates/template-hire";
import {
  type HireBudget,
  type HireLimit,
  type HirePreview,
  type HireRefusal,
  type HireRequest,
  previewOf,
  refusalOf,
} from "./staffing-api";

const metricWords = {
  tokens: msg`tokens`,
  run_seconds: msg`of run time`,
  runs: msg`runs`,
  cost: msg`US dollars`,
} satisfies Record<HireBudget["metric"], ReturnType<typeof msg>>;
const periodWords = {
  day: msg`a day`,
  week: msg`a week`,
  month: msg`a month`,
  total: msg`in total`,
} satisfies Record<HireBudget["period"], ReturnType<typeof msg>>;

export function useBudgetText() {
  const { i18n } = useLingui();
  return (budget: {
    metric: HireBudget["metric"];
    period: HireBudget["period"];
    limit: number;
  }) => {
    const figure =
      budget.metric === "run_seconds"
        ? `${i18n.number(budget.limit / 3600, { maximumFractionDigits: 1 })} h`
        : budget.metric === "cost"
          ? i18n.number(budget.limit, { style: "currency", currency: "USD" })
          : i18n.number(budget.limit);
    const unit = budget.metric === "cost" ? "" : ` ${i18n._(metricWords[budget.metric])}`;
    return `${figure}${unit} ${i18n._(periodWords[budget.period])}`;
  };
}

// The platform's capacity ask: "staffing_capacity: the hire of <key> (<template>@<version>)
// cannot run anywhere: <reason>. A worker in the team's pool needs <harness> ...".
export function capacityOf(prompt: string) {
  const found =
    /^staffing_capacity: the hire of (.+?) \((.+?)@(\d+)\) cannot run anywhere: ([\s\S]+)$/.exec(
      prompt,
    );
  if (!found) return undefined;
  const [, childKey = "", template = "", version = "", missing = ""] = found;
  return { childKey, template, version: Number(version), missing };
}

// What clears a capacity ask, after the platform's own sentence.
export function CapacityNote({ missing }: { missing: string }) {
  return (
    <div className="grid gap-2 text-sm" data-capacity>
      <p>{missing}</p>
      <ul className="flex flex-wrap gap-x-4 gap-y-1">
        <li>
          <Link to="/workers" className="text-link underline-offset-4 hover:underline">
            <Trans>Sign a worker in</Trans>
          </Link>
        </li>
        <li>
          <Link to="/settings/api-keys" className="text-link underline-offset-4 hover:underline">
            <Trans>Set a key</Trans>
          </Link>
        </li>
        <li>
          <Link to="/workers/pair" className="text-link underline-offset-4 hover:underline">
            <Trans>Pair a worker</Trans>
          </Link>
        </li>
      </ul>
    </div>
  );
}

// One sentence per refusal code, each ending "Nothing was hired."
export function RefusalSentence({ refusal, managing }: { refusal: HireRefusal; managing: string }) {
  const { t } = useLingui();
  const capacity = capacityOf(refusal.message);
  const free = useTeam(refusal.team_id ?? "").data;
  const sentence = (() => {
    switch (refusal.code) {
      case "staffing_off":
        return t`${managing} may not hire: its hiring mode is Only people hire.`;
      case "project_closed":
        return t`This project takes no hires by managing teams.`;
      case "free_team_exists":
        return t`${free?.name ?? t`A team`} is this kind of team and is free. The work goes to it instead.`;
      case "account_limited":
        return t`Every login that could run the new team is inside a limit window. Hire again after it resets.`;
      case "budget_exceeds_parent":
        return t`The budget asked for is more than ${managing} has left to carve.`;
      case "over_max_budget_per_hire":
        return t`The budget asked for is above the largest one hire may carve.`;
      case "no_template":
        return t`${managing} was hired blank, so it lists no kinds of team to hire.`;
      case "no_child_entry":
        return t`${managing}'s template lists no such kind of team.`;
      case "team_archived":
        return t`${managing} is archived.`;
      case "staffing_capacity":
        return t`Nothing could run this team.`;
      default:
        return refusal.message;
    }
  })();
  return (
    <div className="grid gap-1.5" data-refusal={refusal.code}>
      <p>
        {sentence} <Trans>Nothing was hired.</Trans>
      </p>
      {refusal.code === "free_team_exists" && free && (
        <Link
          to="/teams/$teamId"
          params={{ teamId: free.id }}
          className="text-sm text-link underline-offset-4 hover:underline"
        >
          <Trans>Open {free.name}</Trans>
        </Link>
      )}
      {capacity && <CapacityNote missing={capacity.missing} />}
    </div>
  );
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid gap-0.5 sm:grid-cols-[9rem_1fr] sm:gap-3">
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 wrap-anywhere">{children}</dd>
    </div>
  );
}

export function LimitLine({
  limit,
  managing,
  kind,
}: {
  limit: HireLimit;
  managing: string;
  kind: string;
}) {
  const { t, i18n } = useLingui();
  const label =
    limit.name === "max_total"
      ? t`${kind} teams under ${managing}`
      : limit.name === "max_on_demand_teams"
        ? t`Teams hired on demand under ${managing}`
        : limit.name === "max_depth"
          ? t`Levels below the top of the org chart`
          : limit.name === "max_hires_per_period"
            ? t`Hires in this period`
            : limit.name;
  return (
    <li
      className="flex items-start gap-1.5"
      data-limit={limit.name}
      data-exceeded={limit.exceeded || undefined}
    >
      {limit.exceeded && (
        <TriangleAlert aria-hidden className="mt-0.5 size-3.5 shrink-0 text-status-needs-you" />
      )}
      <span>
        {label}:{" "}
        <Trans>
          {i18n.number(limit.count)} of {i18n.number(limit.limit)}
        </Trans>
        {limit.exceeded && <> · {t`past the limit`}</>}
      </span>
    </li>
  );
}

// Everything a hire creates, as the platform resolved it at submit: nothing is created that
// these facts do not show.
export function HireFacts({ preview }: { preview: HirePreview }) {
  const { t } = useLingui();
  const members = useMembers().data ?? [];
  const budgetText = useBudgetText();
  const managing = useTeam(preview.managing_team_id).data;
  const revives = useTeam(preview.revives_team_id ?? "").data;
  const managingName = managing?.name ?? t`the managing team`;
  const payer = members.find((member) => member.id === preview.payer_member_id)?.name;
  return (
    <div className="grid gap-3 text-sm" data-hire-facts>
      <dl className="grid gap-1.5">
        <Fact label={t`Kind of team`}>
          {preview.child_key} ·{" "}
          <Trans>
            {preview.template}, version {preview.version}
          </Trans>
        </Fact>
        <Fact label={t`Reports to`}>
          {managing ? (
            <Link to="/teams/$teamId" params={{ teamId: managing.id }} className="hover:underline">
              {managing.name}
            </Link>
          ) : (
            managingName
          )}
        </Fact>
        {preview.revives_team_id && (
          <Fact label={t`Brings back`}>
            <Trans>
              This brings back {revives?.name ?? t`a dismissed team`} with its memory. No new team
              is made.
            </Trans>
          </Fact>
        )}
        <Fact label={t`Pays`}>{payer ?? t`A member`}</Fact>
        <Fact label={t`Budget`}>
          {preview.budgets.length === 0 ? (
            <Trans>None of its own</Trans>
          ) : (
            <ul>
              {preview.budgets.map((budget) => (
                <li key={`${budget.metric}-${budget.period}`}>
                  {budgetText(budget)} · <Trans>carved from {managingName}</Trans>
                </li>
              ))}
            </ul>
          )}
        </Fact>
        <Fact label={t`Counts against`}>
          {preview.limits.length === 0 ? (
            <Trans>No limit</Trans>
          ) : (
            <ul className="grid gap-0.5">
              {preview.limits.map((limit) => (
                <LimitLine
                  key={`${limit.name}-${limit.scope}-${limit.scope_id}`}
                  limit={limit}
                  managing={managingName}
                  kind={preview.child_key}
                />
              ))}
            </ul>
          )}
        </Fact>
      </dl>
      {!preview.revives_team_id && preview.instantiation && (
        <PreviewTree preview={preview.instantiation} />
      )}
    </div>
  );
}

const stateWords = {
  draft: msg`Draft`,
  waiting_person: msg`Waiting for a person`,
  waiting_worker: msg`Waiting for a worker`,
  ready: msg`Ready`,
  denied: msg`Denied`,
  refused: msg`Refused`,
  failed: msg`Failed`,
  withdrawn: msg`Withdrawn`,
};
export type HireStanding = keyof typeof stateWords;

export function standingOf(hire: HireRequest): HireStanding {
  if (hire.state === "pending") return hire.ask_id ? "waiting_worker" : "waiting_person";
  if (hire.state === "denied") return refusalOf(hire.refusal) ? "refused" : "denied";
  return hire.state;
}

export function HireState({ hire }: { hire: HireRequest }) {
  const { i18n } = useLingui();
  const standing = standingOf(hire);
  return (
    <Badge variant={standing === "ready" ? "secondary" : "outline"} data-hire-state={standing}>
      {i18n._(stateWords[standing])}
    </Badge>
  );
}

// A hire request wherever it is listed: its state in words, then the facts it was checked with.
export function HireRequestCard({ hire }: { hire: HireRequest }) {
  const { t } = useLingui();
  const managing = useTeam(hire.managing_team_id).data;
  const created = useTeam(hire.created_team_id ?? "").data;
  const managingName = managing?.name ?? t`the managing team`;
  const preview = previewOf(hire.preview);
  const refusal = refusalOf(hire.refusal);
  const standing = standingOf(hire);
  return (
    <article className="grid gap-3 text-sm" data-hire-request={hire.id}>
      <header className="flex flex-wrap items-center gap-2">
        <h3 className="font-medium">
          <Trans>
            Hire a {hire.child_key} team under {managingName}
          </Trans>
        </h3>
        <HireState hire={hire} />
      </header>
      <div className="grid gap-1.5">
        {standing === "draft" && (
          <p>
            <Trans>
              {managingName} is still writing this request. There is nothing to answer until it is
              submitted, and it may change.
            </Trans>
          </p>
        )}
        {standing === "waiting_person" && (
          <p>
            <Trans>
              It waits for a person to approve it, on the issue it is for and in their inbox.
            </Trans>
          </p>
        )}
        {standing === "waiting_worker" && (
          <p>
            <Trans>
              Nothing can run this team yet. The ask that says what is missing is in the inbox.
            </Trans>
          </p>
        )}
        {standing === "ready" && (
          <p className="flex flex-wrap items-center gap-x-2">
            {hire.revived ? (
              <Trans>
                Ready. {created?.name ?? t`The team`} is back, with its memory and its earlier
                issues.
              </Trans>
            ) : (
              <Trans>Ready. {created?.name ?? t`The team`} was hired.</Trans>
            )}
            {created && (
              <Link
                to="/teams/$teamId"
                params={{ teamId: created.id }}
                className="text-link underline-offset-4 hover:underline"
              >
                <Trans>Open {created.name}</Trans>
              </Link>
            )}
          </p>
        )}
        {standing === "refused" && refusal && (
          <RefusalSentence refusal={refusal} managing={managingName} />
        )}
        {standing === "denied" && (
          <p>
            <Trans>
              A person denied it, or nobody answered in time. Nothing was hired. {managingName} can
              ask again.
            </Trans>
          </p>
        )}
        {standing === "failed" && (
          <p>
            {refusal?.code === "staffing_capacity" ? (
              <RefusalSentence refusal={refusal} managing={managingName} />
            ) : (
              <Trans>
                It was approved, and the hire failed: {refusal?.message ?? t`no reason was given`}.
                Nothing was hired. {managingName} can ask again.
              </Trans>
            )}
          </p>
        )}
        {standing === "withdrawn" && (
          <p>
            <Trans>{managingName} took it back. Nothing was hired.</Trans>
          </p>
        )}
      </div>
      {preview && <HireFacts preview={preview} />}
      <HireTimes hire={hire} />
    </article>
  );
}

function HireTimes({ hire }: { hire: HireRequest }) {
  const { i18n } = useLingui();
  const at = (value: string) => i18n.date(value, { dateStyle: "medium", timeStyle: "short" });
  return (
    <ul className="grid gap-0.5 text-xs text-muted-foreground">
      <li>
        <Trans>Drafted {at(hire.created_at)}</Trans>
      </li>
      {hire.submitted_at && (
        <li>
          <Trans>Submitted {at(hire.submitted_at)}</Trans>
        </li>
      )}
      {hire.decided_at && (
        <li>
          <Trans>Decided {at(hire.decided_at)}</Trans>
        </li>
      )}
    </ul>
  );
}
