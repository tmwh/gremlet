import type { components } from "@gremlet/api-client";

type Schemas = components["schemas"];

export type TerminalAccess = "owner" | "responsible" | "admin";

export function terminalAccess({
  memberId,
  role,
  responsibleId,
  worker,
}: {
  memberId: string;
  role?: Schemas["Role"];
  responsibleId: string;
  worker?: Pick<Schemas["Worker"], "owner_member_id">;
}): TerminalAccess | null {
  if (!memberId) return null;
  if (worker?.owner_member_id) return worker.owner_member_id === memberId ? "owner" : null;
  if (responsibleId === memberId) return "responsible";
  return role === "owner" || role === "admin" ? "admin" : null;
}

export function sentence(text: string) {
  const trimmed = text.trim();
  if (!trimmed) return trimmed;
  const capital = trimmed.charAt(0).toUpperCase() + trimmed.slice(1);
  return /[.!?]$/.test(capital) ? capital : `${capital}.`;
}
