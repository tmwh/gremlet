import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { Input } from "@gremlet/ui/components/input";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { type FormEvent, useId, useState } from "react";
import { useCompany } from "../company/queries";
import { SignIns } from "./sign-ins";
import {
  type ApiToken,
  type Audience,
  TokenError,
  useApiTokens,
  useCreateToken,
  useRevokeToken,
  useTokenScopes,
} from "./tokens-api";

const audiences = [
  {
    value: "mcp",
    label: msg`MCP clients`,
    hint: msg`The Gremlet tools at /mcp`,
  },
  {
    value: "api",
    label: msg`CLI, REST and the change stream`,
    hint: msg`The command line, the REST API and the change stream`,
  },
] as const satisfies readonly { value: Audience; label: unknown; hint: unknown }[];

const lifetimes = [7, 30, 90, 365];

const dialogClass = "max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-md";
const phoneButton = "max-[760px]:min-h-11";
const checkClass = "mt-0.5 size-5 shrink-0 accent-primary";

export function TokensSettings() {
  const company = useCompany();
  if (!company.scope) return null;
  return (
    <div className="space-y-6">
      <PersonalTokens key={company.scope.join("/")} />
      <SignIns key={`sign-ins/${company.scope.join("/")}`} />
    </div>
  );
}

function tokenState(token: ApiToken, now: number) {
  if (token.revoked_at) return "revoked" as const;
  return Date.parse(token.expires_at) <= now ? ("expired" as const) : ("active" as const);
}

function PersonalTokens() {
  const { t, i18n } = useLingui();
  const headingId = useId();
  const tokens = useApiTokens();
  const [creating, setCreating] = useState(false);
  const [revoking, setRevoking] = useState<ApiToken>();
  const now = Date.now();
  const rows = tokens.data?.pages.flatMap((page) => page.items) ?? [];
  const when = (iso: string) => i18n.date(new Date(iso), { dateStyle: "medium" });
  const whenAt = (iso: string) =>
    i18n.date(new Date(iso), { dateStyle: "medium", timeStyle: "short" });

  return (
    <section aria-labelledby={headingId} className="space-y-4 rounded-xl border bg-card p-4 sm:p-5">
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div className="max-w-prose space-y-1">
          <h2 id={headingId} className="font-display text-2xl tracking-tight">
            <Trans>Personal access tokens</Trans>
          </h2>
          <p className="text-sm text-muted-foreground">
            <Trans>
              Ways to use Gremlet as you from outside this app. None of them can do more than you
              can.
            </Trans>
          </p>
        </div>
        {tokens.data && !tokens.isError && (
          <Button size="sm" className={phoneButton} onClick={() => setCreating(true)}>
            <Trans>New token</Trans>
          </Button>
        )}
      </header>
      {tokens.isError ? (
        <div className="flex flex-wrap items-center gap-3">
          <p role="alert" className="text-sm">
            <Trans>Could not load your tokens.</Trans>
          </p>
          <Button
            variant="outline"
            size="sm"
            className={phoneButton}
            onClick={() => void tokens.refetch()}
          >
            <Trans>Try again</Trans>
          </Button>
        </div>
      ) : tokens.isPending ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading your tokens…</Trans>
        </p>
      ) : rows.length === 0 ? (
        <p className="border-t pt-3 text-sm text-muted-foreground">
          <Trans>
            No tokens. Make one for a machine without a browser, or for an MCP client that cannot
            sign in through one.
          </Trans>
        </p>
      ) : (
        <ul className="divide-y border-t">
          {rows.map((token) => {
            const state = tokenState(token, now);
            const where = audiences
              .filter((audience) => token.audiences.includes(audience.value))
              .map((audience) => i18n._(audience.label))
              .join(" · ");
            return (
              <li
                key={token.id}
                data-token={token.id}
                data-token-state={state}
                className={`flex flex-wrap items-center justify-between gap-x-3 gap-y-2 py-3 ${state === "active" ? "" : "opacity-60"}`}
              >
                <div className="min-w-0 flex-1 space-y-1 basis-56">
                  <p className="text-sm font-medium wrap-anywhere">
                    {token.name}{" "}
                    <code className="font-normal text-muted-foreground">…{token.last4}</code>
                  </p>
                  <p className="text-xs text-muted-foreground wrap-anywhere">
                    {where} · {token.scopes.join(", ")}
                  </p>
                  <p className="text-xs text-muted-foreground">
                    {state === "revoked" && token.revoked_at
                      ? t`Revoked ${whenAt(token.revoked_at)}`
                      : state === "expired"
                        ? t`Expired ${when(token.expires_at)}`
                        : t`Expires ${when(token.expires_at)}`}
                    {" · "}
                    {t`Created ${when(token.created_at)}`}
                    {" · "}
                    {token.last_used_at
                      ? t`Last used ${whenAt(token.last_used_at)}`
                      : t`Never used`}
                  </p>
                </div>
                {state === "active" ? (
                  <Button
                    variant="outline"
                    size="sm"
                    className={phoneButton}
                    aria-label={t`Revoke ${token.name}`}
                    onClick={() => setRevoking(token)}
                  >
                    <Trans>Revoke</Trans>
                  </Button>
                ) : (
                  <span className="text-xs text-muted-foreground">
                    {state === "revoked" ? <Trans>Revoked</Trans> : <Trans>Expired</Trans>}
                  </span>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {tokens.hasNextPage && (
        <Button
          variant="outline"
          size="sm"
          className={phoneButton}
          disabled={tokens.isFetchingNextPage}
          onClick={() => void tokens.fetchNextPage()}
        >
          <Trans>Show more</Trans>
        </Button>
      )}
      {creating && <NewTokenDialog onClose={() => setCreating(false)} />}
      {revoking && <RevokeDialog token={revoking} onClose={() => setRevoking(undefined)} />}
    </section>
  );
}

function NewTokenDialog({ onClose }: { onClose: () => void }) {
  const { t, i18n } = useLingui();
  const nameId = useId();
  const lifeId = useId();
  const scopes = useTokenScopes(true);
  const create = useCreateToken();
  const [name, setName] = useState("");
  const [where, setWhere] = useState<Audience[]>([]);
  const [may, setMay] = useState<string[]>([]);
  const [days, setDays] = useState(30);
  const [problem, setProblem] = useState<{
    field: "name" | "where" | "scope" | "form";
    text: string;
  }>();
  const [made, setMade] = useState<{ token: string; name: string }>();
  const [copied, setCopied] = useState<"yes" | "no">();
  const [confirming, setConfirming] = useState(false);
  const elevated = (scopes.data ?? [])
    .filter((scope) => scope.elevated && may.includes(scope.name))
    .map((scope) => scope.name);

  const toggle = <T,>(list: T[], value: T) =>
    list.includes(value) ? list.filter((entry) => entry !== value) : [...list, value];

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (create.isPending) return;
    const label = name.trim();
    if (!label) return setProblem({ field: "name", text: t`Give it a name.` });
    if (where.length === 0)
      return setProblem({ field: "where", text: t`Choose where it is used.` });
    if (may.length === 0)
      return setProblem({ field: "scope", text: t`Tick at least one thing it may do.` });
    setProblem(undefined);
    if (elevated.length > 0 && !confirming) return setConfirming(true);
    create.mutate(
      { name: label, audiences: where, scopes: may, expires_in_days: days },
      {
        onSuccess: (created) => setMade({ token: created.token, name: created.api_token.name }),
        onError: (error) => {
          setConfirming(false);
          setProblem({
            field: "form",
            text:
              error instanceof TokenError && error.code === "session_required"
                ? t`A token cannot make tokens. Sign in to this app to make one.`
                : error instanceof TokenError && error.message
                  ? error.message
                  : t`The token could not be made. Try again.`,
          });
        },
      },
    );
  };

  const copy = async (token: string) => {
    try {
      await navigator.clipboard.writeText(token);
      setCopied("yes");
    } catch {
      setCopied("no");
    }
  };

  if (made)
    return (
      <Dialog open onOpenChange={(open) => !open && onClose()}>
        <DialogContent className={dialogClass} data-token-made>
          <DialogHeader>
            <DialogTitle>
              <Trans>Token made</Trans>
            </DialogTitle>
            <DialogDescription>
              <Trans>
                This is the only time the token is shown. Gremlet keeps its last four characters and
                nothing else.
              </Trans>
            </DialogDescription>
          </DialogHeader>
          <div className="grid gap-2">
            <label htmlFor={nameId} className="text-sm">
              {made.name}
            </label>
            <Input
              id={nameId}
              readOnly
              value={made.token}
              spellCheck={false}
              autoComplete="off"
              className="font-mono max-[760px]:min-h-11"
              onFocus={(event) => event.currentTarget.select()}
            />
            {copied === "yes" && (
              <p role="status" className="text-sm text-muted-foreground">
                <Trans>Copied.</Trans>
              </p>
            )}
            {copied === "no" && (
              <p role="alert" className="text-sm text-destructive">
                <Trans>The browser would not copy it. Select the field and copy it by hand.</Trans>
              </p>
            )}
          </div>
          <DialogFooter>
            <Button variant="outline" className={phoneButton} onClick={() => void copy(made.token)}>
              <Trans>Copy</Trans>
            </Button>
            <Button className={phoneButton} onClick={onClose}>
              <Trans>Done</Trans>
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    );

  if (confirming)
    return (
      <Dialog open onOpenChange={(open) => !open && !create.isPending && onClose()}>
        <DialogContent className={dialogClass} data-token-confirm>
          <DialogHeader>
            <DialogTitle>
              <Trans>Make a token that can change what teams may do?</Trans>
            </DialogTitle>
            <DialogDescription>
              <Trans>
                It will hold these elevated scopes, which change what teams may do or where they
                run: {elevated.join(", ")}. Anything that holds the token can use them as you.
              </Trans>
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              className={phoneButton}
              disabled={create.isPending}
              onClick={() => setConfirming(false)}
            >
              <Trans>Back</Trans>
            </Button>
            <Button
              type="button"
              className={phoneButton}
              disabled={create.isPending}
              onClick={submit}
            >
              <Trans>Make the token</Trans>
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    );

  const fieldProblem = (field: "name" | "where" | "scope") =>
    problem?.field === field && (
      <p role="alert" className="text-sm text-destructive">
        {problem.text}
      </p>
    );

  return (
    <Dialog open onOpenChange={(open) => !open && !create.isPending && onClose()}>
      <DialogContent className={dialogClass}>
        <DialogHeader>
          <DialogTitle>
            <Trans>New token</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>It acts as you, and never for more than your role allows at the time.</Trans>
          </DialogDescription>
        </DialogHeader>
        <form className="grid min-w-0 gap-4" onSubmit={submit} noValidate>
          <div className="grid gap-1.5">
            <label htmlFor={nameId} className="text-sm font-medium">
              <Trans>Name</Trans>
            </label>
            <Input
              id={nameId}
              value={name}
              maxLength={100}
              autoComplete="off"
              aria-invalid={problem?.field === "name"}
              className="max-[760px]:min-h-11"
              onChange={(event) => setName(event.target.value)}
            />
            {fieldProblem("name")}
          </div>
          <fieldset className="grid gap-2">
            <legend className="mb-1 text-sm font-medium">
              <Trans>Where it is used</Trans>
            </legend>
            {audiences.map((audience) => (
              <label key={audience.value} className="flex min-h-11 items-start gap-2.5 text-sm">
                <input
                  type="checkbox"
                  className={checkClass}
                  checked={where.includes(audience.value)}
                  onChange={() => setWhere(toggle(where, audience.value))}
                />
                <span className="min-w-0">
                  {i18n._(audience.label)}
                  <span className="block text-xs text-muted-foreground">
                    {i18n._(audience.hint)}
                  </span>
                </span>
              </label>
            ))}
            {fieldProblem("where")}
          </fieldset>
          <fieldset className="grid gap-2">
            <legend className="mb-1 text-sm font-medium">
              <Trans>What it may do</Trans>
            </legend>
            {scopes.isError ? (
              <p role="alert" className="text-sm">
                <Trans>Could not load what a token may do.</Trans>{" "}
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className={phoneButton}
                  onClick={() => void scopes.refetch()}
                >
                  <Trans>Try again</Trans>
                </Button>
              </p>
            ) : !scopes.data ? (
              <p role="status" className="text-sm text-muted-foreground">
                <Trans>Loading…</Trans>
              </p>
            ) : (
              scopes.data.map((scope) => (
                <label
                  key={scope.name}
                  className={`flex min-h-11 items-start gap-2.5 text-sm ${scope.allowed_by_role ? "" : "opacity-60"}`}
                >
                  <input
                    type="checkbox"
                    className={checkClass}
                    data-scope={scope.name}
                    disabled={!scope.allowed_by_role}
                    checked={scope.allowed_by_role && may.includes(scope.name)}
                    onChange={() => setMay(toggle(may, scope.name))}
                  />
                  <span className="min-w-0">
                    <code className="wrap-anywhere">{scope.name}</code>
                    <span className="block text-xs text-muted-foreground">
                      {scope.description}
                      {scope.elevated && (
                        <span data-elevated className="mt-0.5 block font-medium text-foreground">
                          <Trans>Elevated: only for a token you would trust with this.</Trans>
                        </span>
                      )}
                      {!scope.allowed_by_role && (
                        <>
                          {" "}
                          <Trans>Your role does not allow this.</Trans>
                        </>
                      )}
                    </span>
                  </span>
                </label>
              ))
            )}
            {fieldProblem("scope")}
          </fieldset>
          <div className="grid gap-1.5">
            <label htmlFor={lifeId} className="text-sm font-medium">
              <Trans>Expires</Trans>
            </label>
            <select
              id={lifeId}
              value={days}
              onChange={(event) => setDays(Number(event.target.value))}
              className="h-8 w-full rounded-lg border border-input bg-transparent px-2.5 text-base outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 max-[760px]:min-h-11 md:text-sm"
            >
              {lifetimes.map((count) => (
                <option key={count} value={count}>
                  {t`In ${count} days`}
                </option>
              ))}
            </select>
          </div>
          {problem?.field === "form" && (
            <p role="alert" className="text-sm text-destructive">
              {problem.text}
            </p>
          )}
          <DialogFooter className="mx-0 mb-0 rounded-none border-0 bg-transparent p-0">
            <DialogClose
              render={
                <Button
                  type="button"
                  variant="outline"
                  className={phoneButton}
                  disabled={create.isPending}
                />
              }
            >
              <Trans>Cancel</Trans>
            </DialogClose>
            <Button type="submit" className={phoneButton} disabled={create.isPending}>
              <Trans>Create token</Trans>
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function RevokeDialog({ token, onClose }: { token: ApiToken; onClose: () => void }) {
  const { t } = useLingui();
  const revoke = useRevokeToken();
  const [failed, setFailed] = useState(false);
  return (
    <Dialog open onOpenChange={(open) => !open && !revoke.isPending && onClose()}>
      <DialogContent className={dialogClass}>
        <DialogHeader>
          <DialogTitle>
            <Trans>Revoke {token.name}?</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>Whatever uses it is refused at its next request. This cannot be undone.</Trans>
          </DialogDescription>
        </DialogHeader>
        {failed && (
          <p role="alert" className="text-sm text-destructive">
            {t`The token could not be revoked. Try again.`}
          </p>
        )}
        <DialogFooter>
          <DialogClose
            render={
              <Button variant="outline" className={phoneButton} disabled={revoke.isPending} />
            }
          >
            <Trans>Cancel</Trans>
          </DialogClose>
          <Button
            variant="destructive"
            className={phoneButton}
            disabled={revoke.isPending}
            onClick={() => {
              setFailed(false);
              revoke.mutate(token.id, { onSuccess: onClose, onError: () => setFailed(true) });
            }}
          >
            <Trans>Revoke</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
