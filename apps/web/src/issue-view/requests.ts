import type { components } from "@gremlet/api-client";
import { useQuery } from "@tanstack/react-query";
import { useContext } from "react";
import { ApiSessionContext } from "../api-session";
import { allPages, result, useCompany } from "../company/queries";
import { viewKey } from "./queries";

type Schemas = components["schemas"];
export type Ask = Schemas["Ask"];
export type Approval = Schemas["Approval"];

export type Request = { type: "ask"; ask: Ask } | { type: "approval"; approval: Approval };

export const irreversibleGates = new Set<Schemas["Gate"]>([
  "merge",
  "publish",
  "deploy",
  "delete",
  "external_message",
  "spend",
  "hire",
]);

export function useOpenRequests(issueId: string) {
  const company = useCompany();
  const asks = useQuery({
    queryKey: viewKey(company, issueId, "asks"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/asks", {
          params: { header, query: { issue: issueId, state: "open" } },
          signal,
        }),
      ).items;
    },
  });
  const approvals = useQuery({
    queryKey: viewKey(company, issueId, "approvals"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return allPages(async (cursor) =>
        result(
          await client.GET("/v1/approvals", {
            params: { header, query: { issue: issueId, state: "pending", cursor } },
            signal,
          }),
        ),
      );
    },
  });
  return {
    requests: openRequests(asks.data ?? [], approvals.data ?? []),
    isError: asks.isError || approvals.isError,
  };
}

export const myRequestsKey = (company: ReturnType<typeof useCompany>) =>
  company.key("orchestration", "requests", "mine");

// Every open ask and pending approval across issues that the signed-in member can act on now,
// newest first.
export function useMyRequests() {
  const company = useCompany();
  const session = useContext(ApiSessionContext);
  const memberId = session?.memberId;
  const query = useQuery({
    queryKey: myRequestsKey(company),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const [asks, approvals] = await Promise.all([
        client.GET("/v1/asks", { params: { header, query: { state: "open" } }, signal }),
        allPages(async (cursor) =>
          result(
            await client.GET("/v1/approvals", {
              params: { header, query: { state: "pending", cursor } },
              signal,
            }),
          ),
        ),
      ]);
      return { asks: result(asks).items, approvals };
    },
  });
  const requests = query.data
    ? mine(openRequests(query.data.asks, query.data.approvals), memberId, Date.now()).reverse()
    : [];
  return { ...query, requests };
}

export function mine(requests: Request[], memberId: string | undefined, now: number) {
  return requests.filter((request) =>
    request.type === "ask"
      ? request.ask.answerable_by_member_id === memberId
      : request.approval.decidable_by_member_id === memberId &&
        Date.parse(request.approval.expires_at) > now,
  );
}

export const requestIssueId = (request: Request) =>
  request.type === "ask" ? request.ask.issue_id : request.approval.issue_id;

export function openRequests(asks: Ask[], approvals: Approval[]): Request[] {
  return [
    ...asks.filter((ask) => ask.state === "open").map((ask): Request => ({ type: "ask", ask })),
    ...approvals
      .filter((approval) => approval.state === "pending")
      .map((approval): Request => ({ type: "approval", approval })),
  ].sort((a, b) => Date.parse(createdAt(a)) - Date.parse(createdAt(b)));
}

const createdAt = (request: Request) =>
  request.type === "ask" ? request.ask.created_at : request.approval.created_at;

export const requestId = (request: Request) =>
  request.type === "ask" ? request.ask.id : request.approval.id;

const text = (value: unknown) => (typeof value === "string" && value.trim() ? value : undefined);

// What a harness permission prompt tried to do: the tool and, when its input names one, the
// target (a command, files, an address, or an MCP server's tool).
export function attempt(approval: Pick<Approval, "operation" | "arguments">) {
  const input =
    approval.arguments && typeof approval.arguments === "object"
      ? (approval.arguments as Record<string, unknown>)
      : {};
  const paths = Array.isArray(input.paths) ? input.paths.filter((path) => text(path)) : [];
  const target =
    text(input.command) ??
    text(input.cmd) ??
    text(input.file_path) ??
    text(input.path) ??
    (paths.length > 0 ? paths.join(", ") : undefined) ??
    text(input.url) ??
    text(input.pattern) ??
    (text(input.server) ? [input.server, text(input.tool)].filter(Boolean).join(" · ") : undefined);
  return { tool: approval.operation, target };
}

// The sentence the status line shows while a request waits for a person.
export function requestNote(request: Request) {
  if (request.type === "ask") return request.ask.prompt;
  const { approval } = request;
  if (approval.gate !== "harness_permission") return approval.summary;
  const { tool, target } = attempt(approval);
  return target ? `${tool}: ${target}` : tool;
}

export function argumentsText(value: unknown) {
  if (value === undefined || value === null) return "";
  return typeof value === "string" ? value : JSON.stringify(value, null, 2);
}
