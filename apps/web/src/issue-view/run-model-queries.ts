import type { components } from "@gremlet/api-client";
import { useQueryClient } from "@tanstack/react-query";
import { useCompany } from "../company/queries";
import { viewKey } from "./queries";

type Schemas = components["schemas"];

/// Sets the model and effort one issue's run uses, or clears them with null so the issue runs on
/// the team's own again (AGT-6). Returns the platform's refusal when it has one: a name the
/// team's harness cannot take, or an issue with no team to judge it against.
export function useSetIssueRunModel(issueId: string) {
  const company = useCompany();
  const cache = useQueryClient();
  return async (model: string | null, effort: string | null): Promise<string | undefined> => {
    try {
      const { client, header } = company.request();
      const { response, error } = await client.POST("/v1/issues/{issue}/update", {
        params: { header, path: { issue: issueId } },
        body: { model, effort },
      });
      if (response.ok) return undefined;
      return (error as Schemas["Problem"] | undefined)?.detail || "";
    } catch {
      return "";
    } finally {
      void cache.invalidateQueries({ queryKey: viewKey(company, issueId) });
    }
  };
}
