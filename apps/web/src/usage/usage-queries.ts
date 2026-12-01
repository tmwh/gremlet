import type { components } from "@gremlet/api-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { result, useCompany } from "../company/queries";

type Schemas = components["schemas"];
export type UsageSum = Schemas["UsageSum"];
export type UsageDimension = Schemas["UsageDimension"];
export type Budget = Schemas["Budget"];
export type BudgetSetInput = Schemas["BudgetSetInput"];
export type ModelPrice = Schemas["ModelPrice"];
export type ModelPriceSetInput = Schemas["ModelPriceSetInput"];

export function useUsage(groupBy: UsageDimension, from: string, limit?: number) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("usage", groupBy, from, limit),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/usage", {
          params: { header, query: { group_by: groupBy, from, limit } },
          signal,
        }),
      );
      return items;
    },
  });
}

export function useBudgets() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("budgets"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(await client.GET("/v1/budgets", { params: { header }, signal }));
      return items;
    },
  });
}

export function useModelPrices() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("model-prices"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/model-prices", { params: { header }, signal }),
      );
      return items;
    },
  });
}

async function refused(response: Response) {
  const problem = (await response.json().catch(() => undefined)) as { detail?: string } | undefined;
  throw new Error(problem?.detail ?? `The request failed (${response.status}).`);
}

/** Sets a budget, which is also how one is raised: the same scope, metric and period replaces it. */
export function useSetBudget() {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: async (body: BudgetSetInput) => {
      const { client, header } = company.request();
      const { response } = await client.POST("/v1/budgets", { params: { header }, body });
      if (!response.ok) await refused(response);
    },
    onSettled: () => {
      void cache.invalidateQueries({ queryKey: company.key("budgets") });
      void cache.invalidateQueries({ queryKey: company.key("usage") });
    },
  });
}

export function useSetModelPrice() {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: async (body: ModelPriceSetInput) => {
      const { client, header } = company.request();
      const { response } = await client.POST("/v1/model-prices", { params: { header }, body });
      if (!response.ok) await refused(response);
    },
    onSettled: () => {
      void cache.invalidateQueries({ queryKey: company.key("model-prices") });
      void cache.invalidateQueries({ queryKey: company.key("usage") });
    },
  });
}
