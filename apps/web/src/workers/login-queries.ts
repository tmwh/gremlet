import { type components, resolveApiCredentials } from "@gremlet/api-client";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useContext } from "react";
import { ApiSessionContext } from "../api-session";
import { result, useCompany } from "../company/queries";
import { getInstanceUrl } from "../instance-config";

type Schemas = components["schemas"];
export type Harness = Schemas["Harness"];
export type WorkerLogin = Schemas["WorkerLogin"];
type WorkerLoginListing = Schemas["WorkerLoginListing"];
export type Notice = Schemas["Notice"];
export type OrganizationKey = Schemas["OrganizationKey"];
export type UnofficialLogins = Schemas["UnofficialClientLogins"];

export const harnessNames: Record<Harness, string> = {
  claude_code: "Claude Code",
  codex: "Codex CLI",
  oh_my_pi: "oh-my-pi",
};

export const keyProviders: Record<Harness, string[]> = {
  claude_code: ["anthropic"],
  codex: ["openai"],
  oh_my_pi: ["anthropic", "google", "openai"],
};

export const providerNames: Record<string, string> = {
  anthropic: "Anthropic",
  google: "Google",
  openai: "OpenAI",
};

function useWorkerLoginListing<T>(workerId: string, select: (listing: WorkerLoginListing) => T) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("worker-logins", workerId),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/workers/logins", {
          params: { header, query: { worker_id: workerId } },
          signal,
          cache: "no-store",
        }),
      );
    },
    select,
  });
}

export function useWorkerLogins(workerId: string) {
  return useWorkerLoginListing(workerId, (listing) => listing.items);
}

/** For a worker the member may see, which harnesses the organization has a key for. */
export function useOrganizationKeyCoverage(workerId: string) {
  return useWorkerLoginListing(workerId, (listing) => listing.organization_keys ?? undefined);
}

export function useAllWorkerLogins(enabled = true) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("worker-logins", "all"),
    enabled: Boolean(company.scope) && enabled,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/workers/logins", { params: { header }, signal, cache: "no-store" }),
      );
      return items;
    },
  });
}

// Whether runs of the login's harness on its worker use it: a limited login still does, and
// waits instead of falling back to the organization's key.
export const loginPays = (login?: WorkerLogin) =>
  Boolean(login && login.state === "signed_in" && login.acknowledged && !login.blocked);

// oh-my-pi's login never serves a run in a container, so such a worker always uses a key.
export const loginUnused = (
  harness: Harness,
  worker: Pick<Schemas["Worker"], "container_runtime">,
) => harness === "oh_my_pi" && worker.container_runtime;

// The workers that run a harness on the organization's keys: they have the harness and no login
// of theirs pays for it.
export function workersOnKey(
  harness: Harness,
  workers: Pick<
    Schemas["Worker"],
    "id" | "name" | "harnesses" | "revoked_at" | "container_runtime"
  >[],
  logins: WorkerLogin[],
) {
  return workers
    .filter(
      (worker) =>
        !worker.revoked_at &&
        worker.harnesses.some((entry) => entry.harness === harness) &&
        (loginUnused(harness, worker) ||
          !loginPays(
            logins.find((login) => login.worker_id === worker.id && login.harness === harness),
          )),
    )
    .map((worker) => worker.name);
}

export function useOrganizationKeys(enabled = true) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("organization-keys"),
    enabled:
      Boolean(company.scope) && enabled && (company.role === "owner" || company.role === "admin"),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/organization/keys", {
          params: { header },
          signal,
          cache: "no-store",
        }),
      );
      return items;
    },
  });
}

export function useUnofficialLogins() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("unofficial-client-logins"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/organization", { params: { header }, signal, cache: "no-store" }),
      ).unofficial_client_logins;
    },
  });
}

export function useLoginActions() {
  const company = useCompany();
  const session = useContext(ApiSessionContext);
  const cache = useQueryClient();
  const refresh = (...parts: unknown[]) =>
    cache.invalidateQueries({ queryKey: company.key(...parts) });
  return {
    refresh,
    async notice(query: Schemas["WorkerLoginNoticeInput"]) {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/workers/logins/notice", {
          params: { header, query },
          cache: "no-store",
        }),
      );
    },
    async acknowledge(body: Schemas["WorkerLoginAcknowledgeInput"]) {
      const { client, header } = company.request();
      return result(
        await client.POST("/v1/workers/logins/acknowledge", { params: { header }, body }),
      );
    },
    async choose(body: Schemas["WorkerLoginChooseInput"]) {
      const { client, header } = company.request();
      return result(await client.POST("/v1/workers/logins/choose", { params: { header }, body }));
    },
    async signOut(body: Schemas["WorkerLoginSignOutInput"]) {
      const { client, header } = company.request();
      return result(await client.POST("/v1/workers/logins/sign-out", { params: { header }, body }));
    },
    async deleteKey(harness: Harness, provider: string) {
      const { client, header } = company.request();
      result(
        await client.POST("/v1/organization/keys/delete", {
          params: { header },
          body: { harness, provider },
        }),
      );
    },
    async setKey(harness: Harness, provider: string | undefined, apiKey: string) {
      if (!session || getInstanceUrl()?.origin !== session.origin) throw new Error();
      const { credentials, headers } = await resolveApiCredentials(session.credential);
      if (getInstanceUrl()?.origin !== session.origin) throw new Error();
      const response = await fetch(
        new Request(new URL("/v1/organization/keys", session.origin), {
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
          body: JSON.stringify({ harness, provider, api_key: apiKey }),
        }),
      );
      void response.body?.cancel().catch(() => {});
      if (!response.ok) throw new Error();
    },
    async updateUnofficialLogins(unofficial_client_logins: UnofficialLogins) {
      const { client, header } = company.request();
      result(
        await client.POST("/v1/organization/settings", {
          params: { header },
          body: { unofficial_client_logins },
        }),
      );
    },
    async removeWorker(workerId: string) {
      const { client, header } = company.request();
      result(
        await client.POST("/v1/workers/remove", { params: { header }, body: { id: workerId } }),
      );
    },
  };
}
