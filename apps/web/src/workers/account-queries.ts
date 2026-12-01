import { type components, resolveApiCredentials } from "@gremlet/api-client";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useContext } from "react";
import { ApiSessionContext } from "../api-session";
import { result, useCompany } from "../company/queries";
import { getInstanceUrl } from "../instance-config";

type Schemas = components["schemas"];
type AccountResponse = Schemas["Account"];
type AccountDetails = Pick<Schemas["AccountCreateInput"], "harness" | "label" | "provider">;
export type Account = ReturnType<typeof accountMetadata>;
export type Worker = Schemas["Worker"];
export type UnofficialLogins = Schemas["UnofficialClientLogins"];

function accountMetadata({
  id,
  harness,
  provider,
  kind,
  label,
  official_client,
  blocked,
  acknowledged_version,
  notice,
  presence,
}: AccountResponse) {
  return {
    id,
    harness,
    provider,
    kind,
    label,
    official_client,
    blocked,
    acknowledged_version,
    notice: notice && {
      kind: notice.kind,
      version: notice.version,
      text: notice.text,
      confirmation: notice.confirmation,
    },
    presence: presence.map(({ worker_id, state }) => ({ worker_id, state })),
  };
}

export function useAccounts() {
  const company = useCompany();
  const session = useContext(ApiSessionContext);
  const cache = useQueryClient();
  const accountsKey = company.key("accounts");
  const settingsKey = company.key("account-policy");
  const accounts = useQuery({
    queryKey: accountsKey,
    enabled: Boolean(company.scope && session?.memberId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/accounts", { params: { header }, signal, cache: "no-store" }),
      );
      return items
        .filter((account) => account.member_id === session?.memberId)
        .map(accountMetadata);
    },
  });
  const settings = useQuery({
    queryKey: settingsKey,
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { unofficial_client_logins } = result(
        await client.GET("/v1/organization", { params: { header }, signal, cache: "no-store" }),
      );
      return unofficial_client_logins;
    },
  });

  return {
    accounts,
    settings,
    refreshAccounts: () => cache.invalidateQueries({ queryKey: accountsKey }),
    refreshSettings: () => cache.invalidateQueries({ queryKey: settingsKey }),
    async addSubscription(details: AccountDetails) {
      const { client, header } = company.request();
      const account = result(
        await client.POST("/v1/accounts", {
          params: { header },
          body: { ...details, kind: "subscription" },
        }),
      );
      return account.member_id === session?.memberId ? account.id : undefined;
    },
    async addApiKey(details: AccountDetails, apiKey: string) {
      if (!session || getInstanceUrl()?.origin !== session.origin) throw new Error();
      const { credentials, headers } = await resolveApiCredentials(session.credential);
      if (getInstanceUrl()?.origin !== session.origin) throw new Error();
      const response = await fetch(
        new Request(new URL("/v1/accounts", session.origin), {
          method: "POST",
          credentials,
          redirect: "error",
          cache: "no-store",
          headers: {
            ...headers,
            "Content-Type": "application/json",
            "Gremlet-Organization": session.organizationId,
            ...(session.credential.kind === "cookie" && { "Gremlet-Client": "web" }),
          },
          body: JSON.stringify({ ...details, kind: "api_key", api_key: apiKey }),
        }),
      );
      void response.body?.cancel().catch(() => {});
      if (!response.ok) throw new Error();
    },
    async acknowledge(body: Schemas["AccountAcknowledgeInput"]) {
      const { client, header } = company.request();
      result(await client.POST("/v1/accounts/acknowledge", { params: { header }, body }));
    },
    async deleteAccount(accountId: string) {
      const { client, header } = company.request();
      result(
        await client.POST("/v1/accounts/delete", {
          params: { header },
          body: { account_id: accountId },
        }),
      );
    },
    async updateSettings(unofficial_client_logins: UnofficialLogins) {
      const { client, header } = company.request();
      result(
        await client.POST("/v1/organization/settings", {
          params: { header },
          body: { unofficial_client_logins },
        }),
      );
    },
  };
}
