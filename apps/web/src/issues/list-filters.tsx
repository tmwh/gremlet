import { Button } from "@gremlet/ui/components/button";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { ChevronDown } from "lucide-react";
import { type ComponentProps, type FormEvent, type ReactNode, useId, useState } from "react";
import { type Project, result, type Team, useCompany } from "../company/queries";
import { useMembers } from "../issue-view/queries";
import type { IssueFilters } from "../use-issue-list";
import { statuses, statusLabels, statusType, statusTypeLabels } from "./list-status";

const priorityLabels = {
  none: msg`No priority`,
  low: msg`Low`,
  medium: msg`Medium`,
  high: msg`High`,
  urgent: msg`Urgent`,
} satisfies Record<NonNullable<IssueFilters["priority"]>, ReturnType<typeof msg>>;

const fieldClass = "grid min-w-0 gap-1.5 text-xs font-medium";
const chipClass =
  "relative inline-flex min-h-9 cursor-pointer items-center rounded-full border px-3 text-sm outline-offset-2 has-focus-visible:outline-2 has-focus-visible:outline-ring has-checked:border-primary has-checked:bg-primary has-checked:text-primary-foreground max-[760px]:min-h-11";
const selectClass =
  "h-9 w-full min-w-0 rounded-lg border border-input bg-card px-2.5 text-sm text-foreground outline-offset-2 focus-visible:outline-2 focus-visible:outline-ring max-[760px]:h-11 max-[760px]:text-base";

export function IssueListFilters({
  filters,
  onChange,
  projects,
  teams,
  memberId,
  issues = [],
}: {
  filters: IssueFilters;
  onChange: (filters: IssueFilters) => void;
  projects: Project[];
  teams: Team[];
  memberId: string;
  issues?: { key: string; title: string }[];
}) {
  const { i18n, t } = useLingui();
  const { project_id, assignee_team_id, status, ...advanced } = filters;
  const advancedCount = Object.values(advanced).filter(Boolean).length;
  const chosenTeam = teams.find(({ id }) => id === assignee_team_id);
  const projectTeams = project_id
    ? teams.filter((team) => team.project_id === project_id)
    : chosenTeam
      ? [chosenTeam]
      : [];
  const [reset, setReset] = useState(0);
  const [advancedOpen, setAdvancedOpen] = useState(false);

  return (
    <section aria-label={t`Issue filters`} className="mb-4 space-y-3">
      <Chips
        label={t`Project`}
        value={project_id}
        all={t`All projects`}
        options={projects.map((project) => ({ id: project.id, name: project.name }))}
        onChange={(project) =>
          onChange({
            ...filters,
            project_id: project,
            assignee_team_id: chosenTeam?.project_id === project ? assignee_team_id : undefined,
          })
        }
      />
      {projectTeams.length > 0 && (
        <Chips
          label={t`Team`}
          value={assignee_team_id}
          all={t`All teams`}
          options={projectTeams.map((team) => ({ id: team.id, name: team.name }))}
          onChange={(team) => onChange({ ...filters, assignee_team_id: team })}
        />
      )}
      <div className="grid gap-3 sm:grid-cols-3">
        <FilterSelect
          label={t`Status`}
          value={status ?? ""}
          onChange={(event) => {
            const next = (event.target.value || undefined) as IssueFilters["status"];
            onChange({
              ...filters,
              status: next,
              status_type:
                next && statusType[next] !== filters.status_type ? undefined : filters.status_type,
            });
          }}
        >
          <option value="">{t`All statuses`}</option>
          {statuses.map((option) => (
            <option key={option} value={option}>
              {i18n._(statusLabels[option])}
            </option>
          ))}
        </FilterSelect>
      </div>
      <div className="relative">
        <details
          className="group rounded-lg border bg-card"
          onToggle={(event) => setAdvancedOpen(event.currentTarget.open)}
        >
          <summary className="flex min-h-9 cursor-pointer max-[760px]:min-h-11 list-none items-center gap-2 rounded-lg px-3 text-sm font-medium outline-offset-2 focus-visible:outline-2 focus-visible:outline-ring [&::-webkit-details-marker]:hidden">
            <ChevronDown
              aria-hidden
              className="size-4 transition-transform group-open:rotate-180 motion-reduce:transition-none"
            />
            <Trans>Advanced filters</Trans>
            {advancedCount > 0 && <span className="text-muted-foreground">({advancedCount})</span>}
          </summary>
          {advancedOpen && (
            <AdvancedFilters
              key={reset}
              filters={filters}
              memberId={memberId}
              issues={issues}
              onChange={onChange}
            />
          )}
        </details>
        {(project_id || assignee_team_id || status || advancedCount > 0) && (
          <Button
            variant="ghost"
            size="sm"
            className="mt-1"
            onClick={(event) => {
              event.currentTarget.closest("section")?.querySelector("input")?.focus();
              setReset(reset + 1);
              onChange({});
            }}
          >
            <Trans>Clear filters</Trans>
          </Button>
        )}
      </div>
    </section>
  );
}

// The project and team filters: one tap each, the chosen one pressed.
function Chips({
  label,
  value,
  all,
  options,
  onChange,
}: {
  label: string;
  value?: string | null;
  all: string;
  options: { id: string; name: string }[];
  onChange: (id: string | undefined) => void;
}) {
  const group = useId();
  const chip = (id: string | undefined, name: string) => (
    <label key={id ?? ""} className={chipClass}>
      <input
        type="radio"
        name={group}
        className="sr-only"
        checked={(value ?? undefined) === id}
        onChange={() => onChange(id)}
      />
      {name}
    </label>
  );
  return (
    <div role="radiogroup" aria-label={label} className="flex flex-wrap gap-2">
      {chip(undefined, all)}
      {options.map((option) => chip(option.id, option.name))}
    </div>
  );
}

function useLabels() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("labels"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(await client.GET("/v1/labels", { params: { header }, signal })).items;
    },
  });
}

function AdvancedFilters({
  filters,
  onChange,
  memberId,
  issues,
}: {
  filters: IssueFilters;
  onChange: (filters: IssueFilters) => void;
  memberId: string;
  issues: { key: string; title: string }[];
}) {
  const { i18n, t } = useLingui();
  const members = useMembers().data ?? [];
  const labels = useLabels().data ?? [];
  const parentsId = useId();
  function apply(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const values = new FormData(event.currentTarget);
    const text = (field: string) => String(values.get(field) ?? "").trim() || undefined;
    const member = (field: string) => {
      const option = text(field);
      return option === "me" ? memberId : option;
    };
    const type = text("status_type") as IssueFilters["status_type"];
    onChange({
      ...filters,
      assignee_member_id: member("assignee_member"),
      responsible_member_id: member("responsible_member"),
      status:
        type && filters.status && statusType[filters.status] !== type ? undefined : filters.status,
      status_type: type,
      priority: text("priority") as IssueFilters["priority"],
      label: text("label"),
      parent_issue: text("parent_issue"),
      unread: values.has("unread") || undefined,
      include_archived: values.has("include_archived") || undefined,
    });
  }

  return (
    <form onSubmit={apply} className="grid gap-4 border-t p-3 sm:grid-cols-2 lg:grid-cols-3">
      <MemberFilter
        name="assignee_member"
        value={filters.assignee_member_id}
        memberId={memberId}
        members={members}
        label={t`Assigned member`}
      />
      <MemberFilter
        name="responsible_member"
        value={filters.responsible_member_id}
        memberId={memberId}
        members={members}
        label={t`Responsible member`}
      />
      <FilterSelect
        key={filters.status_type ?? ""}
        label={t`Status type`}
        name="status_type"
        defaultValue={filters.status_type ?? ""}
      >
        <option value="">{t`Open or closed`}</option>
        <option value="open">{i18n._(statusTypeLabels.open)}</option>
        <option value="closed">{i18n._(statusTypeLabels.closed)}</option>
      </FilterSelect>
      <FilterSelect label={t`Priority`} name="priority" defaultValue={filters.priority ?? ""}>
        <option value="">{t`All priorities`}</option>
        {Object.entries(priorityLabels).map(([value, label]) => (
          <option key={value} value={value}>
            {i18n._(label)}
          </option>
        ))}
      </FilterSelect>
      <FilterSelect
        key={labels.length}
        label={t`Label`}
        name="label"
        defaultValue={filters.label ?? ""}
      >
        <option value="">{t`Any label`}</option>
        {filters.label && !labels.includes(filters.label) && (
          <option value={filters.label}>{filters.label}</option>
        )}
        {labels.map((label) => (
          <option key={label} value={label}>
            {label}
          </option>
        ))}
      </FilterSelect>
      <div className={fieldClass}>
        <label htmlFor={`${parentsId}-input`}>
          <Trans>Parent issue</Trans>
        </label>
        <input
          id={`${parentsId}-input`}
          name="parent_issue"
          list={parentsId}
          className={selectClass}
          defaultValue={filters.parent_issue ?? ""}
          placeholder={t`Its key or title`}
          autoComplete="off"
        />
        <datalist id={parentsId}>
          {issues.map((issue) => (
            <option key={issue.key} value={issue.key}>
              {issue.title}
            </option>
          ))}
        </datalist>
      </div>
      <div className="flex flex-wrap items-center gap-x-5 gap-y-2 sm:col-span-2 lg:col-span-3">
        <FilterCheckbox name="unread" checked={filters.unread}>
          <Trans>Unread only</Trans>
        </FilterCheckbox>
        <FilterCheckbox name="include_archived" checked={filters.include_archived}>
          <Trans>Include archived</Trans>
        </FilterCheckbox>
        <Button variant="outline" size="sm" type="submit" className="sm:ml-auto">
          <Trans>Apply filters</Trans>
        </Button>
      </div>
    </form>
  );
}

function MemberFilter({
  name,
  value,
  memberId,
  members,
  label,
}: {
  name: string;
  value?: string | null;
  memberId: string;
  members: { id: string; name: string }[];
  label: string;
}) {
  const { t } = useLingui();
  const others = members.filter((member) => member.id !== memberId);
  return (
    <FilterSelect
      key={members.length}
      label={label}
      name={name}
      defaultValue={value === memberId ? "me" : (value ?? "")}
    >
      <option value="">{t`Any member`}</option>
      <option value="me">{t`Current member (me)`}</option>
      {value && value !== memberId && !others.some((member) => member.id === value) && (
        <option value={value}>{t`A former member`}</option>
      )}
      {others.map((member) => (
        <option key={member.id} value={member.id}>
          {member.name}
        </option>
      ))}
    </FilterSelect>
  );
}

function FilterSelect({ label, ...props }: ComponentProps<"select"> & { label: string }) {
  const id = useId();
  return (
    <div className={fieldClass}>
      <label htmlFor={id}>{label}</label>
      <select {...props} id={id} className={selectClass} />
    </div>
  );
}

function FilterCheckbox({
  name,
  checked,
  children,
}: {
  name: string;
  checked?: boolean | null;
  children: ReactNode;
}) {
  return (
    <label className="flex min-h-9 items-center gap-2 text-sm max-[760px]:min-h-11">
      <input
        name={name}
        type="checkbox"
        defaultChecked={Boolean(checked)}
        className="size-4 accent-primary"
      />
      {children}
    </label>
  );
}
