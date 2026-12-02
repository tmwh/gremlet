import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@gremlet/ui/components/table";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { Check, Circle, Folder, Users } from "lucide-react";
import { useId } from "react";
import type { Issue } from "../use-issue-list";
import { statusColors, statuses, statusLabels, statusTypeLabels } from "./list-status";

export function IssueRows({
  issues,
  projects,
  teams,
  memberId,
  activeId,
  selected,
  marking,
  onActive,
  onMarkRead,
}: {
  issues: Issue[];
  projects: Map<string, string>;
  teams: Map<string, string>;
  memberId: string;
  activeId?: string;
  selected: boolean;
  marking: boolean;
  onActive: (issue: Issue) => void;
  onMarkRead: (issue: Issue) => void;
}) {
  const { i18n, t } = useLingui();
  const unread = issues.some((issue) => issue.unread_comments > 0 || issue.unread_mentions > 0);
  return (
    <Table aria-label={t`Organization issues`} className="table-fixed">
      <colgroup>
        <col className="w-16 sm:w-28" />
        <col />
        <col className={unread ? "w-13" : "w-2"} />
      </colgroup>
      <TableHeader className="sr-only">
        <TableRow>
          <TableHead scope="col">
            <Trans>Key</Trans>
          </TableHead>
          <TableHead scope="col">
            <Trans>Title</Trans>
          </TableHead>
          <TableHead scope="col">
            <Trans>Actions</Trans>
          </TableHead>
        </TableRow>
      </TableHeader>
      {statuses.map((status) => {
        const rows = issues.filter((issue) => issue.status === status);
        const [first] = rows;
        if (!first) return null;
        const statusLabel = i18n._(statusLabels[status]);
        const typeLabel = i18n._(statusTypeLabels[first.status_type]);

        return (
          <TableBody key={status} className="border-b last:border-b-0">
            <TableRow className="bg-muted/50">
              <TableHead
                scope="rowgroup"
                colSpan={3}
                className="h-auto whitespace-normal px-3 py-2.5 sm:px-4"
              >
                <div className="flex flex-wrap items-center gap-2">
                  <Circle
                    aria-hidden
                    className={`size-3 shrink-0 fill-current ${statusColors[status]}`}
                  />
                  <h2 className="font-medium">{statusLabel}</h2>
                  <Badge variant="outline">{typeLabel}</Badge>
                  {!selected && (
                    <span className="text-xs tabular-nums text-muted-foreground">
                      {i18n.number(rows.length)}
                    </span>
                  )}
                </div>
              </TableHead>
            </TableRow>
            {rows.map((issue) => (
              <IssueRow
                key={issue.id}
                issue={issue}
                projectName={projects.get(issue.project_id)}
                teamName={issue.assignee_team_id ? teams.get(issue.assignee_team_id) : undefined}
                memberId={memberId}
                selected={selected}
                active={activeId === issue.id}
                marking={marking}
                onActive={() => onActive(issue)}
                onMarkRead={() => onMarkRead(issue)}
              />
            ))}
          </TableBody>
        );
      })}
    </Table>
  );
}

function IssueRow({
  issue,
  projectName,
  teamName,
  memberId,
  active,
  selected,
  marking,
  onActive,
  onMarkRead,
}: {
  issue: Issue;
  projectName?: string;
  teamName?: string;
  memberId: string;
  active: boolean;
  selected: boolean;
  marking: boolean;
  onActive: () => void;
  onMarkRead: () => void;
}) {
  const { i18n, t } = useLingui();
  const hasUnread = issue.unread_comments > 0 || issue.unread_mentions > 0;
  const key = issue.key;
  const titleId = useId();
  return (
    <TableRow
      data-state={active || selected ? "selected" : undefined}
      onFocus={onActive}
      className="align-top data-[state=selected]:bg-accent/55"
    >
      <TableCell className="py-3 pr-2 pl-3 align-top font-mono text-xs leading-5 whitespace-normal text-muted-foreground wrap-anywhere sm:pr-3 sm:pl-4">
        {key}
      </TableCell>
      <TableCell
        aria-labelledby={titleId}
        className="min-w-0 px-1 py-3 align-top whitespace-normal wrap-anywhere"
      >
        {selected ? (
          <p id={titleId} className="font-semibold">
            {issue.title}
          </p>
        ) : (
          <Link
            id={titleId}
            to="/issues"
            search={{ issue: key }}
            data-issue-row={issue.id}
            aria-keyshortcuts="J K"
            className="rounded-xs leading-5 font-medium hover:text-link hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
            onClick={onActive}
          >
            {issue.title}
          </Link>
        )}
        <div className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
          <span className="inline-flex min-w-0 items-start gap-1">
            <Folder aria-hidden className="mt-0.5 size-3 shrink-0" />
            <span>
              <span className="sr-only">
                <Trans>Project:</Trans>{" "}
              </span>
              {projectName ?? issue.project_id}
            </span>
          </span>
          <span className="inline-flex min-w-0 items-start gap-1">
            <Users aria-hidden className="mt-0.5 size-3 shrink-0" />
            {issue.assignee_team_id ? (
              <span>
                <span className="sr-only">
                  <Trans>Team:</Trans>{" "}
                </span>
                {teamName ?? issue.assignee_team_id}
              </span>
            ) : issue.assignee_member_id === memberId ? (
              <Trans>Assigned to me</Trans>
            ) : issue.assignee_member_id ? (
              <span>
                <Trans>Member ID:</Trans> {issue.assignee_member_id}
              </span>
            ) : (
              <Trans>Unassigned</Trans>
            )}
          </span>
          <time
            dateTime={issue.updated_at}
            title={i18n.date(new Date(issue.updated_at), {
              dateStyle: "medium",
              timeStyle: "short",
            })}
          >
            <span className="sr-only">
              <Trans>Updated:</Trans>{" "}
            </span>
            {relativeAge(issue.updated_at, i18n.locale)}
          </time>
          {issue.archived_at && (
            <Badge variant="outline">
              <Trans>Archived</Trans>
            </Badge>
          )}
        </div>
        {hasUnread && (
          <div className="mt-2 flex flex-wrap gap-1.5">
            {issue.unread_comments > 0 && (
              <Badge variant="secondary">
                <Plural
                  value={issue.unread_comments}
                  one="# unread comment"
                  other="# unread comments"
                />
              </Badge>
            )}
            {issue.unread_mentions > 0 && (
              <Badge variant="outline" className="text-status-needs-you">
                <Plural
                  value={issue.unread_mentions}
                  one="# unread mention"
                  other="# unread mentions"
                />
              </Badge>
            )}
          </div>
        )}
      </TableCell>
      <TableCell className="px-0 py-2 text-center align-top sm:pr-2">
        {hasUnread && (
          <Button
            variant="ghost"
            size="icon"
            aria-label={t`Mark ${key} as read`}
            title={t`Mark read (E)`}
            aria-keyshortcuts="E"
            aria-disabled={marking}
            onClick={onMarkRead}
          >
            <Check aria-hidden />
          </Button>
        )}
      </TableCell>
    </TableRow>
  );
}

function relativeAge(timestamp: string, locale: string) {
  const minutes = Math.max(0, Math.floor((Date.now() - new Date(timestamp).getTime()) / 60_000));
  const relative = new Intl.RelativeTimeFormat(locale, { numeric: "auto", style: "short" });
  if (minutes < 60) return relative.format(-minutes, "minute");
  if (minutes < 1_440) return relative.format(-Math.floor(minutes / 60), "hour");
  return relative.format(-Math.floor(minutes / 1_440), "day");
}
