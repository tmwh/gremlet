import { Badge } from "@gremlet/ui/components/badge";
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
import { Trans, useLingui } from "@lingui/react/macro";
import { type FormEvent, useContext, useId, useRef, useState } from "react";
import { ApiSessionContext } from "../api-session";
import { useCompany } from "../company/queries";
import { useMembers, useWorkers } from "../issue-view/queries";
import {
  type Harness,
  harnessNames,
  type OrganizationKey,
  useAllWorkerLogins,
  useLoginActions,
  useOrganizationKeys,
  useUnofficialLogins,
  workersOnKey,
} from "./login-queries";

type Action =
  | { kind: "set"; harness: Harness; key?: OrganizationKey }
  | { kind: "delete"; key: OrganizationKey };

const fieldClass =
  "h-8 w-full rounded-lg border border-input bg-background px-2.5 py-1 text-base outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 md:text-sm";
const fixedProvider: Partial<Record<Harness, string>> = {
  claude_code: "anthropic",
  codex: "openai",
};

export function OrganizationKeys() {
  const { t, i18n } = useLingui();
  const company = useCompany();
  const keys = useOrganizationKeys();
  const workers = useWorkers();
  const logins = useAllWorkerLogins();
  const members = useMembers().data ?? [];
  const session = useContext(ApiSessionContext);
  const api = useLoginActions();
  const headingId = useId();
  const returnFocus = useRef<HTMLElement>(null);
  const [action, setAction] = useState<Action>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const editable = company.role === "owner" || company.role === "admin";
  const date = new Intl.DateTimeFormat(i18n.locale, { dateStyle: "medium" });
  const onKey = (harness: Harness) =>
    workers.data && logins.data ? workersOnKey(harness, workers.data, logins.data) : undefined;
  const list = (names: string[]) =>
    new Intl.ListFormat(i18n.locale, { style: "long", type: "conjunction" }).format(names);

  function setBy(key: OrganizationKey) {
    const on = date.format(new Date(key.created_at));
    if (!key.created_by_member_id) return t`${key.provider} key · set on ${on}.`;
    const who =
      key.created_by_member_id === session?.memberId
        ? t`you`
        : (members.find((member) => member.id === key.created_by_member_id)?.name ?? t`a member`);
    return t`${key.provider} key · set by ${who} on ${on}.`;
  }

  function usedBy(harness: Harness) {
    const hosts = onKey(harness);
    if (!hosts) return undefined;
    const name = harnessNames[harness];
    if (hosts.length === 0)
      return t`Every worker with ${name} is signed in, so only workers created on demand use this key.`;
    return hosts.length === 1
      ? t`${hosts[0]} runs ${name} on this key.`
      : t`${list(hosts)} run ${name} on this key.`;
  }

  function open(next: Action, trigger: HTMLElement) {
    returnFocus.current = trigger;
    setError("");
    setAction(next);
  }

  async function write(step: () => Promise<void>, failure: string) {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await step();
      setAction(undefined);
    } catch {
      setError(failure);
    } finally {
      setBusy(false);
      void api.refresh("organization-keys");
    }
  }

  return (
    <section aria-labelledby={headingId} className="space-y-4 rounded-xl border bg-card p-4 sm:p-5">
      <div className="max-w-prose space-y-1">
        <h2 id={headingId} className="font-display text-2xl tracking-tight">
          <Trans>API keys</Trans>
        </h2>
        <p className="text-sm text-muted-foreground">
          <Trans>
            A worker that is not signed in to a harness uses the organization's key for it. Workers
            created on demand use only these.
          </Trans>
        </p>
      </div>
      {keys.isError ? (
        <div className="flex flex-wrap items-center gap-3">
          <p role="alert" className="text-sm">
            <Trans>Could not load the organization's keys.</Trans>
          </p>
          <Button variant="outline" size="sm" onClick={() => void keys.refetch()}>
            <Trans>Try again</Trans>
          </Button>
        </div>
      ) : keys.isPending ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading keys…</Trans>
        </p>
      ) : (
        <ul aria-label={t`API keys by harness`} className="divide-y border-t">
          {(Object.keys(harnessNames) as Harness[]).map((harness) => {
            const key = keys.data.find((entry) => entry.harness === harness);
            const name = harnessNames[harness];
            return (
              <li
                key={harness}
                aria-label={name}
                className="flex flex-wrap items-center justify-between gap-3 py-3"
              >
                <div className="min-w-0 space-y-0.5">
                  <p className="font-medium">{name}</p>
                  <p className="text-sm text-muted-foreground wrap-anywhere">
                    {key ? setBy(key) : t`No key`}
                  </p>
                  {key && usedBy(harness) && (
                    <p className="text-sm wrap-anywhere" data-key-workers>
                      {usedBy(harness)}
                    </p>
                  )}
                </div>
                {editable && (
                  <div className="flex flex-wrap gap-1">
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={(event) => open({ kind: "set", harness, key }, event.currentTarget)}
                    >
                      {key ? t`Replace key` : t`Add key`}
                    </Button>
                    {key && (
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={(event) => open({ kind: "delete", key }, event.currentTarget)}
                      >
                        <Trans>Remove key</Trans>
                      </Button>
                    )}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {!editable && (
        <p className="text-sm text-muted-foreground">
          <Trans>Only owners and admins can change the organization's keys.</Trans>
        </p>
      )}
      <Dialog
        open={Boolean(action)}
        onOpenChange={(next) => {
          if (!next && !busy) setAction(undefined);
        }}
      >
        <DialogContent
          className="max-h-[90dvh] overflow-y-auto sm:max-w-lg"
          showCloseButton={!busy}
          finalFocus={() => (returnFocus.current?.isConnected ? returnFocus.current : undefined)}
        >
          {action?.kind === "set" && (
            <KeyForm
              harness={action.harness}
              current={action.key}
              busy={busy}
              error={error}
              onSubmit={(provider, apiKey) =>
                void write(
                  () => api.setKey(action.harness, provider, apiKey),
                  t`Could not save the key. Enter it again to retry.`,
                )
              }
            />
          )}
          {action?.kind === "delete" && (
            <>
              <DialogHeader>
                <DialogTitle>
                  <Trans>Remove key</Trans>
                </DialogTitle>
                <DialogDescription>
                  <Trans>
                    Remove the organization's {harnessNames[action.key.harness]} key. Workers that
                    are not signed in to {harnessNames[action.key.harness]} can no longer run its
                    teams.
                  </Trans>
                </DialogDescription>
              </DialogHeader>
              {usedBy(action.key.harness) && (
                <p className="text-sm" data-key-workers>
                  {(onKey(action.key.harness)?.length ?? 0) > 0
                    ? `${usedBy(action.key.harness)} ${t`Runs that need it wait until a key is set or the worker is signed in.`}`
                    : usedBy(action.key.harness)}
                </p>
              )}
              {error && (
                <p role="alert" className="text-sm text-destructive">
                  {error}
                </p>
              )}
              <DialogFooter>
                <DialogClose render={<Button type="button" variant="outline" disabled={busy} />}>
                  <Trans>Cancel</Trans>
                </DialogClose>
                <Button
                  variant="destructive"
                  disabled={busy}
                  onClick={() =>
                    void write(
                      () => api.deleteKey(action.key.harness),
                      t`Could not remove the key.`,
                    )
                  }
                >
                  <Trans>Remove key</Trans>
                </Button>
              </DialogFooter>
            </>
          )}
        </DialogContent>
      </Dialog>
    </section>
  );
}

function KeyForm({
  harness,
  current,
  busy,
  error,
  onSubmit,
}: {
  harness: Harness;
  current?: OrganizationKey;
  busy: boolean;
  error: string;
  onSubmit: (provider: string | undefined, apiKey: string) => void;
}) {
  const { t } = useLingui();
  const keyInput = useRef<HTMLInputElement>(null);
  const providerInput = useRef<HTMLInputElement>(null);
  const [validation, setValidation] = useState("");
  const name = harnessNames[harness];

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const apiKey = keyInput.current?.value ?? "";
    if (keyInput.current) keyInput.current.value = "";
    if (busy) return;
    const provider = fixedProvider[harness] ? undefined : (providerInput.current?.value ?? "");
    if (provider !== undefined && !/^[a-z][a-z0-9-]{0,39}$/.test(provider)) {
      setValidation(
        t`Enter a provider using 1 to 40 lowercase letters, digits, or hyphens, starting with a letter.`,
      );
      providerInput.current?.focus();
      return;
    }
    if (!apiKey || apiKey.includes("\0") || new TextEncoder().encode(apiKey).length > 65536) {
      setValidation(t`Enter an API key between 1 byte and 64 KiB with no null characters.`);
      keyInput.current?.focus();
      return;
    }
    setValidation("");
    onSubmit(provider, apiKey);
  }

  return (
    <form method="post" autoComplete="off" onSubmit={submit} className="grid gap-4">
      <DialogHeader>
        <DialogTitle>{current ? t`Replace the ${name} key` : t`Add a ${name} key`}</DialogTitle>
        <DialogDescription>
          <Trans>Stored encrypted. Gremlet never shows it again.</Trans>
        </DialogDescription>
      </DialogHeader>
      {fixedProvider[harness] ? (
        <p className="text-sm">
          <Trans>Provider</Trans>: <Badge variant="outline">{fixedProvider[harness]}</Badge>
        </p>
      ) : (
        <label className="grid gap-1.5">
          <span>
            <Trans>Provider</Trans>
          </span>
          <input
            ref={providerInput}
            className={fieldClass}
            defaultValue={current?.provider}
            placeholder="openai"
            required
            disabled={busy}
            spellCheck={false}
            autoCapitalize="off"
          />
        </label>
      )}
      <label className="grid gap-1.5">
        <span>
          <Trans>API key</Trans>
        </span>
        <input
          ref={keyInput}
          className={fieldClass}
          type="password"
          autoComplete="new-password"
          autoCapitalize="off"
          spellCheck={false}
          disabled={busy}
          required
        />
      </label>
      {(validation || error) && (
        <p role="alert" className="text-sm text-destructive">
          {validation || error}
        </p>
      )}
      <DialogFooter>
        <DialogClose render={<Button type="button" variant="outline" disabled={busy} />}>
          <Trans>Cancel</Trans>
        </DialogClose>
        <Button type="submit" disabled={busy}>
          <Trans>Save key</Trans>
        </Button>
      </DialogFooter>
    </form>
  );
}

export function UnofficialClientSettings() {
  const { t } = useLingui();
  const company = useCompany();
  const settings = useUnofficialLogins();
  const api = useLoginActions();
  const headingId = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const editable = company.role === "owner" || company.role === "admin";
  const allowed = settings.data === "allowed";

  async function toggle() {
    if (!editable || busy || !settings.data) return;
    setBusy(true);
    setError("");
    try {
      await api.updateUnofficialLogins(allowed ? "forbidden" : "allowed");
    } catch {
      setError(t`Could not update the organization policy.`);
    } finally {
      setBusy(false);
      void api.refresh("unofficial-client-logins");
      void api.refresh("worker-logins");
    }
  }

  return (
    <section aria-labelledby={headingId} className="space-y-3 rounded-xl border bg-card p-4 sm:p-5">
      <h2 id={headingId} className="font-display text-2xl tracking-tight">
        <Trans>Unofficial clients</Trans>
      </h2>
      <p className="max-w-prose text-sm text-muted-foreground">
        <Trans>
          Forbidding unofficial clients stops workers from signing in to oh-my-pi with a
          subscription and stops new runs from using such logins. Runs already underway and API keys
          are unaffected.
        </Trans>
      </p>
      {settings.isError ? (
        <div className="flex flex-wrap items-center gap-3">
          <p role="alert" className="text-sm">
            <Trans>Could not load the organization policy.</Trans>
          </p>
          <Button variant="outline" size="sm" onClick={() => void settings.refetch()}>
            <Trans>Try again</Trans>
          </Button>
        </div>
      ) : settings.isPending ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading organization policy…</Trans>
        </p>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <Badge variant="outline">{allowed ? t`Allowed` : t`Forbidden`}</Badge>
          {editable && (
            <Button
              role="switch"
              aria-label={t`Allow unofficial client logins`}
              aria-checked={allowed}
              variant="outline"
              size="sm"
              disabled={busy}
              onClick={() => void toggle()}
            >
              {allowed ? t`Forbid unofficial client logins` : t`Allow unofficial client logins`}
            </Button>
          )}
        </div>
      )}
      {!editable && (
        <p className="text-sm text-muted-foreground">
          <Trans>Only owners and admins can change this setting.</Trans>
        </p>
      )}
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
    </section>
  );
}
