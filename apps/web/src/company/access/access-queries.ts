import type { components } from "@gremlet/api-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { result, useCompany } from "../queries";

type Schemas = components["schemas"];
export type GrantedMember = Schemas["AccessGrant"];
export type GrantedTeam = Schemas["AccessTeamGrant"];
export type SuggestedMember = Schemas["SuggestedGrant"];

/// The private project or team whose access the panel shows.
export type AccessTarget = { kind: "project"; id: string } | { kind: "team"; id: string };

/// Who a grant is for: a member, whose own reach it widens, or a team, whose runs read through it.
export type GrantSubject = { memberId: string } | { subjectTeamId: string };

const where = (target: AccessTarget) =>
  target.kind === "project" ? { project_id: target.id } : { team_id: target.id };

const keyOf = (target: AccessTarget) => ["access-grants", target.kind, target.id] as const;

// Who has access to a private project or team: the members given it, the teams whose runs read
// through it, and the members a screen offers ticked because losing access would take from them a
// team they answer for.
export function useAccessGrants(target: AccessTarget) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key(...keyOf(target)),
    enabled: Boolean(company.scope) && Boolean(target.id),
    retry: false,
    queryFn: ({ signal }) => {
      const { client, header } = company.request();
      return client
        .GET("/v1/access-grants", { params: { header, query: where(target) }, signal })
        .then(result);
    },
  });
}

function useGrant(target: AccessTarget, path: "/v1/access-grants" | "/v1/access-grants/remove") {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: (subject: GrantSubject) => {
      const { client, header } = company.request();
      const body = {
        ...where(target),
        member_id: "memberId" in subject ? subject.memberId : null,
        subject_team_id: "subjectTeamId" in subject ? subject.subjectTeamId : null,
      };
      return (
        path === "/v1/access-grants"
          ? client.POST("/v1/access-grants", { params: { header }, body })
          : client.POST("/v1/access-grants/remove", { params: { header }, body })
      ).then(result);
    },
    onSuccess: () => cache.invalidateQueries({ queryKey: company.key(...keyOf(target)) }),
  });
}

export function useGiveAccess(target: AccessTarget) {
  return useGrant(target, "/v1/access-grants");
}

export function useRemoveAccess(target: AccessTarget) {
  return useGrant(target, "/v1/access-grants/remove");
}
