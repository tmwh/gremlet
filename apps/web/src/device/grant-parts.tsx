import type { components } from "@gremlet/api-client";
import { Trans } from "@lingui/react/macro";
import type { ReactNode } from "react";

type Scope = components["schemas"]["SignInScope"];

export type Membership = { id: string; name: string; role: string };

const startTicked = ["read", "issues"];

/** What starts ticked on a sign-in page: only reading and issue work, and only when asked for and held. Anything more takes the member's own tick, because the request may come from someone else. */
export const initialScopes = (scopes: Scope[]) =>
  scopes
    .filter((scope) => scope.requested && scope.allowed_by_role && startTicked.includes(scope.name))
    .map((scope) => scope.name);

const checkClass = "mt-0.5 size-5 shrink-0 accent-primary sm:size-4";

/** The member's organizations, each with their role; choosing one reads the request again there. */
export function OrganizationChoice({
  organizations,
  chosen,
  disabled,
  name,
  explanation,
  problem,
  onChoose,
}: {
  organizations: Membership[];
  chosen: { id: string; name: string; role: string };
  disabled: boolean;
  name: string;
  explanation: ReactNode;
  problem?: string;
  onChoose: (id: string) => void;
}) {
  if (organizations.length <= 1) {
    return (
      <p>
        <Trans>
          In {chosen.name}, where you are {chosen.role}.
        </Trans>
      </p>
    );
  }
  return (
    <fieldset className="grid gap-2" disabled={disabled}>
      <legend className="mb-1 font-medium">
        <Trans>Organization</Trans>
      </legend>
      {organizations.map((organization) => (
        <label key={organization.id} className="flex min-h-11 items-center gap-2.5">
          <input
            type="radio"
            name={name}
            className={checkClass}
            checked={organization.id === chosen.id}
            onChange={() => onChoose(organization.id)}
          />
          <span className="min-w-0 wrap-anywhere">
            {organization.name} · {organization.role}
          </span>
        </label>
      ))}
      <p className="text-muted-foreground">{explanation}</p>
      {problem && <p role="alert">{problem}</p>}
    </fieldset>
  );
}

/** The scopes the client asked for, each a checkbox: only what is ticked is granted. */
export function ScopeChoice({
  scopes,
  ticked,
  disabled,
  asked,
  elevatedNote,
  nothingAllowed,
  onToggle,
}: {
  scopes: Scope[];
  ticked: string[];
  disabled: boolean;
  asked: ReactNode;
  elevatedNote: ReactNode;
  nothingAllowed: ReactNode;
  onToggle: (name: string) => void;
}) {
  const requested = scopes.filter((scope) => scope.requested);
  return (
    <fieldset className="grid gap-2" disabled={disabled}>
      <legend className="mb-1 font-medium">
        <Trans>What it may do</Trans>
      </legend>
      <p className="text-muted-foreground">{asked}</p>
      {requested.map((scope) => (
        <label
          key={scope.name}
          className={`flex min-h-11 items-start gap-2.5 ${scope.allowed_by_role ? "" : "opacity-60"}`}
        >
          <input
            type="checkbox"
            className={checkClass}
            data-scope={scope.name}
            disabled={!scope.allowed_by_role}
            checked={scope.allowed_by_role && ticked.includes(scope.name)}
            onChange={() => onToggle(scope.name)}
          />
          <span className="min-w-0">
            <code className="wrap-anywhere">{scope.name}</code>
            <span className="block text-xs text-muted-foreground">
              {scope.description}
              {scope.elevated && (
                <span data-elevated className="mt-0.5 block font-medium text-foreground">
                  {elevatedNote}
                </span>
              )}
              {!scope.allowed_by_role && (
                <span className="mt-0.5 block font-medium text-foreground">
                  <Trans>Your role does not allow this.</Trans>
                </span>
              )}
            </span>
          </span>
        </label>
      ))}
      {requested.every((scope) => !scope.allowed_by_role) ? (
        <p role="alert" data-nothing-allowed>
          {nothingAllowed}
        </p>
      ) : (
        ticked.length === 0 && (
          <p role="alert" data-tick-one>
            <Trans>Tick at least one.</Trans>
          </p>
        )
      )}
    </fieldset>
  );
}
