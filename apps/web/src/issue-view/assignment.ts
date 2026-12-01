import type { components } from "@gremlet/api-client";
import { useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { useCompany, useTeams } from "../company/queries";
import type { Comment, Entry } from "./conversation-model";
import { useMembers } from "./queries";

type Assignment = components["schemas"]["Assignment"];

export function useIssueAssignments(issueId: string, version: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("assignments", issueId, version),
    enabled: Boolean(company.scope && issueId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/issues/{issue}/assignments", {
        params: { header, path: { issue: issueId } },
        signal,
      });
      if (!data) throw new Error(error?.detail ?? "");
      return data.items;
    },
  });
}

// How an assignment was made, as the line in the conversation and as the short note under the
// issue's team.
export function useAssignmentWords(comments: readonly Comment[]) {
  const { t } = useLingui();
  const teams = useTeams().data ?? [];
  const members = useMembers().data ?? [];
  const team = (id?: string | null) => teams.find((entry) => entry.id === id)?.name ?? t`a team`;
  const member = (id?: string | null) =>
    members.find((entry) => entry.id === id)?.name ?? t`a person`;
  const target = (assignment: Assignment) =>
    assignment.team_id ? team(assignment.team_id) : member(assignment.member_id);
  const rule = (assignment: Assignment) => {
    const labels = (assignment.rule_labels ?? []).join(t` or `);
    return labels
      ? t`rule ${assignment.rule_position ?? "?"}, label ${labels}`
      : t`rule ${assignment.rule_position ?? "?"}`;
  };
  const by = (assignment: Assignment) =>
    assignment.by_team_id ? team(assignment.by_team_id) : member(assignment.by_member_id);
  return {
    line(assignment: Assignment) {
      const to = target(assignment);
      if (!assignment.team_id && !assignment.member_id) return t`Unassigned by ${by(assignment)}`;
      switch (assignment.how) {
        case "rule":
          return t`Assigned to ${to} by ${rule(assignment)}`;
        case "intake":
          return t`Assigned to ${to}, the intake team: no rule matched`;
        case "send_back": {
          const why = comments.find((comment) => comment.id === assignment.comment_id)?.body;
          return why
            ? t`Sent back to intake by ${by(assignment)}: “${why.trim()}”`
            : t`Sent back to intake by ${by(assignment)}`;
        }
        default:
          return t`Assigned to ${to} by ${by(assignment)}`;
      }
    },
    short(assignment: Assignment) {
      switch (assignment.how) {
        case "rule":
          return t`By ${rule(assignment)}`;
        case "intake":
          return t`The intake team: no rule matched`;
        case "send_back":
          return t`Sent back by ${by(assignment)}`;
        default:
          return t`Assigned by ${by(assignment)}`;
      }
    },
  };
}

const startOf = (entry: Entry) =>
  entry.type === "run" || entry.type === "work"
    ? entry.startedAt
    : entry.type === "comment"
      ? entry.comment.created_at
      : entry.at;

// Places each assignment's line in the conversation at the time it was made.
export function withAssignments(
  entries: Entry[],
  assignments: readonly Assignment[],
  line: (assignment: Assignment) => string,
): Entry[] {
  const merged = [...entries];
  for (const assignment of [...assignments].sort((a, b) =>
    a.created_at.localeCompare(b.created_at),
  )) {
    const at = merged.findIndex((entry) => startOf(entry) > assignment.created_at);
    const notice: Entry = {
      type: "notice",
      id: `assignment-${assignment.created_at}-${assignment.team_id ?? assignment.member_id ?? ""}`,
      level: "info",
      code: "assignment",
      text: line(assignment),
      at: assignment.created_at,
    };
    if (at < 0) merged.push(notice);
    else merged.splice(at, 0, notice);
  }
  return merged;
}
