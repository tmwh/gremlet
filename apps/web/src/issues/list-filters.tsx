import { Button } from "@gremlet/ui/components/button";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { ChevronDown } from "lucide-react";
import { type ComponentProps, type FormEvent, type ReactNode, useId, useState } from "react";
import type { Project, Team } from "../company/queries";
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
const selectClass =
  "h-9 w-full min-w-0 rounded-lg border border-input bg-card px-2.5 text-sm text-foreground outline-offset-2 focus-visible:outline-2 focus-visible:outline-ring";

export function IssueListFilters({
  filters,
  onChange,
  projects,
  teams,
  memberId,
}: {
  filters: IssueFilters;
  onChange: (filters: IssueFilters) => void;
  projects: Project[];
  teams: Team[];
  memberId: string;
}) {
  const { i18n, t } = useLingui();
  const { project_id, assignee_team_id, status, ...advanced } = filters;
  const advancedCount = Object.values(advanced).filter(Boolean).length;
  const projectTeams = project_id ? teams.filter((team) => team.project_id === project_id) : teams;
  const [reset, setReset] = useState(0);

  return (
    <section aria-label={t`Issue filters`} className="mb-4 space-y-3">
      <div className="grid gap-3 sm:grid-cols-3">
        <FilterSelect
          label={t`Project`}
          value={project_id ?? ""}
          onChange={(event) => {
            const project = event.target.value || undefined;
            const team = teams.find(({ id }) => id === assignee_team_id);
            onChange({
              ...filters,
              project_id: project,
              assignee_team_id:
                !project || team?.project_id === project ? assignee_team_id : undefined,
            });
          }}
        >
          <option value="">{t`All projects`}</option>
          {project_id && !projects.some(({ id }) => id === project_id) && (
            <option value={project_id}>{project_id}</option>
          )}
          {projects.map((project) => (
            <option key={project.id} value={project.id}>
              {project.name}
            </option>
          ))}
        </FilterSelect>
        <FilterSelect
          label={t`Team`}
          value={assignee_team_id ?? ""}
          onChange={(event) =>
            onChange({ ...filters, assignee_team_id: event.target.value || undefined })
          }
        >
          <option value="">{t`All teams`}</option>
          {assignee_team_id && !projectTeams.some(({ id }) => id === assignee_team_id) && (
            <option value={assignee_team_id}>{assignee_team_id}</option>
          )}
          {projectTeams.map((team) => (
            <option key={team.id} value={team.id}>
              {project_id
                ? team.name
                : [projects.find(({ id }) => id === team.project_id)?.key, team.name]
                    .filter(Boolean)
                    .join(" / ")}
            </option>
          ))}
        </FilterSelect>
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
        <details className="group rounded-lg border bg-card">
          <summary className="flex min-h-9 cursor-pointer list-none items-center gap-2 rounded-lg px-3 text-sm font-medium outline-offset-2 focus-visible:outline-2 focus-visible:outline-ring [&::-webkit-details-marker]:hidden">
            <ChevronDown
              aria-hidden
              className="size-4 transition-transform group-open:rotate-180 motion-reduce:transition-none"
            />
            <Trans>Advanced filters</Trans>
            {advancedCount > 0 && <span className="text-muted-foreground">({advancedCount})</span>}
          </summary>
          <AdvancedFilters key={reset} filters={filters} memberId={memberId} onChange={onChange} />
        </details>
        {(project_id || assignee_team_id || status || advancedCount > 0) && (
          <Button
            variant="ghost"
            size="sm"
            className="mt-1"
            onClick={(event) => {
              event.currentTarget.closest("section")?.querySelector("select")?.focus();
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

function AdvancedFilters({
  filters,
  onChange,
  memberId,
}: {
  filters: IssueFilters;
  onChange: (filters: IssueFilters) => void;
  memberId: string;
}) {
  const { i18n, t } = useLingui();
  function apply(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const values = new FormData(event.currentTarget);
    const text = (field: string) => String(values.get(field) ?? "").trim() || undefined;
    const member = (field: string) => {
      const option = values.get(field);
      return option === "me" ? memberId : option === "id" ? text(`${field}_id`) : undefined;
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
        label={t`Assigned member`}
        idLabel={t`Assigned member ID`}
      />
      <MemberFilter
        name="responsible_member"
        value={filters.responsible_member_id}
        memberId={memberId}
        label={t`Responsible member`}
        idLabel={t`Responsible member ID`}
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
      <label className={fieldClass}>
        <Trans>Label</Trans>
        <input name="label" className={selectClass} defaultValue={filters.label ?? ""} />
      </label>
      <label className={fieldClass}>
        <Trans>Parent issue key or ID</Trans>
        <input
          name="parent_issue"
          className={selectClass}
          defaultValue={filters.parent_issue ?? ""}
        />
      </label>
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
  label,
  idLabel,
}: {
  name: string;
  value?: string | null;
  memberId: string;
  label: string;
  idLabel: string;
}) {
  const { t } = useLingui();
  const [mode, setMode] = useState(value === memberId ? "me" : value ? "id" : "");
  const [id, setId] = useState(value && value !== memberId ? value : "");
  return (
    <div className="grid content-start gap-2">
      <FilterSelect
        label={label}
        name={name}
        value={mode}
        onChange={(event) => setMode(event.target.value)}
      >
        <option value="">{t`Any member`}</option>
        <option value="me">{t`Current member (me)`}</option>
        <option value="id">{t`Another member by ID`}</option>
      </FilterSelect>
      {mode === "id" && (
        <label className={fieldClass}>
          {idLabel}
          <input
            name={`${name}_id`}
            className={selectClass}
            value={id}
            onChange={(event) => setId(event.target.value)}
            required
            placeholder="mem_…"
            spellCheck={false}
            autoCapitalize="none"
          />
        </label>
      )}
    </div>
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
    <label className="flex min-h-9 items-center gap-2 text-sm">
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
