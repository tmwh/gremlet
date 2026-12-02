import { useQuery } from "@tanstack/react-query";
import { myRequestsKey } from "../../issue-view/requests";
import { allPages, result, useCompany } from "../queries";

// The team's rule changes that wait for a person: pending approvals of the context_change gate. The
// key sits under the member's requests, so deciding one on any card reloads this list too.
export function useTeamProposals(teamId: string) {
  const company = useCompany();
  const query = useQuery({
    queryKey: [...myRequestsKey(company), "context-change", teamId],
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return allPages(async (cursor) =>
        result(
          await client.GET("/v1/approvals", {
            params: { header, query: { state: "pending", team_id: teamId, cursor } },
            signal,
          }),
        ),
      );
    },
  });
  return {
    ...query,
    proposals: (query.data ?? []).filter((approval) => approval.gate === "context_change"),
  };
}
