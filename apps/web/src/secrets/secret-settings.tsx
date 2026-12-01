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
import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useContext, useId, useRef, useState } from "react";
import { ApiSessionContext } from "../api-session";
import { result, useCompany } from "../company/queries";

type Scope =
  | { kind: "organization" }
  | { kind: "member" }
  | { kind: "project"; id: string }
  | { kind: "issue"; id: string };
type Action = { kind: "add" } | { kind: "replace" | "delete"; name: string };

export function SecretSettings({ scope }: { scope: Scope }) {
  const company = useCompany();
  const session = useContext(ApiSessionContext);
  if (!company.scope || !session) return null;
  const params =
    scope.kind === "organization"
      ? {}
      : scope.kind === "member"
        ? { member_id: session.memberId }
        : scope.kind === "project"
          ? { project_id: scope.id }
          : { issue_id: scope.id };
  const editable =
    scope.kind === "member" ||
    scope.kind === "issue" ||
    company.role === "owner" ||
    company.role === "admin";
  return (
    <SecretPanel
      key={JSON.stringify([company.scope, scope.kind, params, editable])}
      kind={scope.kind}
      params={params}
      editable={editable}
    />
  );
}

function SecretPanel({
  kind,
  params,
  editable,
}: {
  kind: Scope["kind"];
  params: { project_id?: string; member_id?: string; issue_id?: string };
  editable: boolean;
}) {
  const { t, i18n } = useLingui();
  const company = useCompany();
  const queryClient = useQueryClient();
  const headingId = useId();
  const nameId = useId();
  const valueId = useId();
  const nameInput = useRef<HTMLInputElement>(null);
  const valueInput = useRef<HTMLInputElement>(null);
  const returnFocus = useRef<HTMLElement>(null);
  const addButton = useRef<HTMLButtonElement>(null);
  const [action, setAction] = useState<Action>();
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState("");
  const queryKey = company.key("secrets", kind, params);
  const secrets = useQuery({
    queryKey,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/secrets", {
          params: { header, query: params },
          cache: "no-store",
          signal,
        }),
      );
      return items.map(({ id, name, updated_at, last_used_at }) => ({
        id,
        name,
        updated_at,
        last_used_at,
      }));
    },
  });
  const [title, injection] = {
    organization: [
      t`Organization secrets`,
      t`Given to runs in this organization as environment variables unless a narrower scope overrides them.`,
    ],
    project: [
      t`Project secrets`,
      t`Given to this project's runs as environment variables unless a member or issue secret overrides them.`,
    ],
    member: [
      t`My secrets`,
      t`Given as environment variables only to runs you are responsible for. An issue secret with the same name takes precedence.`,
    ],
    issue: [
      t`Issue secrets`,
      t`Given only to this issue's runs as environment variables. They override secrets with the same name from broader scopes.`,
    ],
  }[kind];

  function open(next: Action, trigger: HTMLElement) {
    returnFocus.current = trigger;
    setFormError("");
    setAction(next);
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!action || busy || !editable) return;
    const name = action.kind === "add" ? (nameInput.current?.value.trim() ?? "") : action.name;
    const removing = action.kind === "delete";
    const field = valueInput.current;
    const value = field?.value ?? "";
    if (field) field.value = "";

    if (!removing) {
      if (!/^[a-z_][a-z0-9_]{0,127}$/i.test(name)) {
        setFormError(
          t`Use an environment variable name: a letter or underscore, then letters, digits, and underscores.`,
        );
        nameInput.current?.focus();
        return;
      }
      if (!value || value.includes("\0") || new TextEncoder().encode(value).length > 65536) {
        setFormError(t`Enter a value between 1 byte and 64 KiB with no null characters.`);
        field?.focus();
        return;
      }
    }

    setFormError("");
    setBusy(true);
    try {
      const { client, header } = company.request();
      const response = removing
        ? await client.POST("/v1/secrets/delete", { params: { header }, body: { ...params, name } })
        : await client.POST("/v1/secrets", {
            params: { header },
            body: { ...params, name, value },
            cache: "no-store",
          });
      if (!removing && response.response.status === 400 && response.error?.detail) {
        setFormError(response.error.detail);
        nameInput.current?.focus();
        return;
      }
      if (!response.response.ok) throw new Error();
    } catch {
      setFormError(
        removing
          ? t`Could not delete the secret.`
          : t`Could not save the secret. Enter the value again to retry.`,
      );
      return;
    } finally {
      setBusy(false);
    }
    if (removing) returnFocus.current = addButton.current;
    setAction(undefined);
    void queryClient.invalidateQueries({ queryKey, exact: true });
  }

  return (
    <section aria-labelledby={headingId} className="space-y-4 rounded-xl border bg-card p-4 sm:p-5">
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div className="max-w-prose space-y-1">
          <h2 id={headingId} className="font-display text-2xl tracking-tight">
            {title}
          </h2>
          <p className="text-sm text-muted-foreground">{injection}</p>
          <p className="text-sm text-muted-foreground">
            <Trans>
              Values are never shown again. A value a program prints can enter the transcript. Use
              scoped, revocable credentials.
            </Trans>
          </p>
        </div>
        {editable && secrets.data && !secrets.isError && (
          <Button
            ref={addButton}
            size="sm"
            onClick={(event) => open({ kind: "add" }, event.currentTarget)}
          >
            <Trans>Add secret</Trans>
          </Button>
        )}
      </header>
      {!editable && (
        <p className="text-sm text-muted-foreground">
          <Trans>Only owners and admins can change these secrets.</Trans>
        </p>
      )}
      {secrets.isError ? (
        <div className="flex flex-wrap items-center gap-3">
          <p role="alert" className="text-sm">
            <Trans>Could not load secret names.</Trans>
          </p>
          <Button variant="outline" size="sm" onClick={() => void secrets.refetch()}>
            <Trans>Try again</Trans>
          </Button>
        </div>
      ) : secrets.isPending ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading secret names…</Trans>
        </p>
      ) : secrets.data.length === 0 ? (
        <p className="border-t pt-3 text-sm text-muted-foreground">
          <Trans>No secrets in this scope.</Trans>
        </p>
      ) : (
        <ul className="divide-y border-t">
          {secrets.data.map(({ id, name, updated_at, last_used_at }) => (
            <li key={id} className="flex flex-wrap items-center justify-between gap-2 py-3">
              <div className="min-w-0 space-y-1">
                <code className="text-sm wrap-anywhere">{name}</code>
                <div className="flex flex-wrap gap-x-3 text-xs text-muted-foreground">
                  <span>{t`Updated ${i18n.date(new Date(updated_at))}`}</span>
                  <span>
                    {last_used_at
                      ? t`Last used ${i18n.date(new Date(last_used_at))}`
                      : t`Never used`}
                  </span>
                </div>
              </div>
              {editable && (
                <div className="flex gap-1">
                  <Button
                    variant="outline"
                    size="sm"
                    aria-label={t`Replace ${name}`}
                    onClick={(event) => open({ kind: "replace", name }, event.currentTarget)}
                  >
                    <Trans>Replace</Trans>
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    aria-label={t`Delete ${name}`}
                    onClick={(event) => open({ kind: "delete", name }, event.currentTarget)}
                  >
                    <Trans>Delete</Trans>
                  </Button>
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
      <Dialog
        open={Boolean(action)}
        onOpenChange={(open) => {
          if (open || busy) return;
          if (valueInput.current) valueInput.current.value = "";
          setAction(undefined);
        }}
      >
        <DialogContent
          showCloseButton={!busy}
          finalFocus={() =>
            returnFocus.current?.isConnected ? returnFocus.current : addButton.current
          }
        >
          {action && (
            <form method="post" autoComplete="off" onSubmit={submit} className="grid gap-4">
              <DialogHeader>
                <DialogTitle>
                  {action.kind === "add"
                    ? t`Add secret`
                    : action.kind === "replace"
                      ? t`Replace secret`
                      : t`Delete secret`}
                </DialogTitle>
                <DialogDescription>
                  {action.kind === "delete"
                    ? t`New runs will no longer receive ${action.name} from this scope. A broader secret with the same name may apply instead.`
                    : injection}
                </DialogDescription>
              </DialogHeader>
              {action.kind !== "delete" && (
                <div className="grid gap-2">
                  <label htmlFor={nameId}>
                    <Trans>Environment variable name</Trans>
                  </label>
                  <Input
                    ref={nameInput}
                    id={nameId}
                    defaultValue={action.kind === "replace" ? action.name : ""}
                    readOnly={action.kind === "replace"}
                    disabled={busy}
                    required
                    maxLength={128}
                    spellCheck={false}
                    autoCapitalize="off"
                  />
                  <label htmlFor={valueId}>
                    <Trans>Secret value</Trans>
                  </label>
                  <input
                    ref={valueInput}
                    id={valueId}
                    type="password"
                    autoComplete="new-password"
                    spellCheck={false}
                    disabled={busy}
                    required
                    className="h-8 w-full rounded-lg border border-input bg-transparent px-2.5 py-1 text-base outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 md:text-sm"
                  />
                  <p className="text-xs text-muted-foreground">
                    <Trans>
                      The value is never shown again. Use a scoped, revocable credential.
                    </Trans>
                  </p>
                </div>
              )}
              {formError && (
                <p role="alert" className="text-sm text-destructive">
                  {formError}
                </p>
              )}
              <DialogFooter className="mx-0 mb-0 rounded-none border-0 bg-transparent p-0">
                <DialogClose render={<Button type="button" variant="outline" disabled={busy} />}>
                  <Trans>Cancel</Trans>
                </DialogClose>
                <Button
                  type="submit"
                  variant={action.kind === "delete" ? "destructive" : "default"}
                  disabled={busy}
                >
                  {action.kind === "delete" ? t`Delete secret` : t`Save secret`}
                </Button>
              </DialogFooter>
            </form>
          )}
        </DialogContent>
      </Dialog>
    </section>
  );
}
