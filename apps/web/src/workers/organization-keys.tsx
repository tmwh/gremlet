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
  keyProviders,
  type OrganizationKey,
  providerNames,
  useAllWorkerLogins,
  useLoginActions,
  useOrganizationKeys,
  useUnofficialLogins,
  workersOnKey,
} from "./login-queries";

type Action =
  | { kind: "set"; harness: Harness; provider: string; key?: OrganizationKey }
  | { kind: "delete"; key: OrganizationKey };

const fieldClass =
  "h-8 w-full rounded-lg border border-input bg-background px-2.5 py-1 text-base outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 md:text-sm";
const providerName = (provider: string) => providerNames[provider] ?? provider;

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

  function usedBy(key: OrganizationKey) {
    const hosts = onKey(key.harness);
    if (!hosts) return undefined;
    const name = harnessNames[key.harness];
    const anyWorker = workers.data?.some(
      (worker) =>
        !worker.revoked_at && worker.harnesses.some((entry) => entry.harness === key.harness),
    );
    if (hosts.length === 0)
      return anyWorker
        ? t`Every worker with ${name} is signed in, so only workers created on demand use this key.`
        : t`No worker has ${name} yet, so only workers created on demand use this key.`;
    if (keyProviders[key.harness].length > 1) {
      const provider = providerName(key.provider);
      return hosts.length === 1
        ? t`${hosts[0]} runs ${name} on the organization's keys, and on this one when the team lead's model is ${provider}'s.`
        : t`${list(hosts)} run ${name} on the organization's keys, and on this one when the team lead's model is ${provider}'s.`;
    }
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
            created on demand use only these. oh-my-pi takes a key per provider, and a run uses the
            one for the provider of its team lead's model.
          </Trans>
        </p>
      </div>
      {!editable ? (
        <p className="text-sm text-muted-foreground">
          <Trans>Only owners and admins see the organization's keys.</Trans>
        </p>
      ) : keys.isError ? (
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
          {(Object.keys(harnessNames) as Harness[]).flatMap((harness) =>
            keyProviders[harness].map((provider) => {
              const key = keys.data.find(
                (entry) => entry.harness === harness && entry.provider === provider,
              );
              const name = harnessNames[harness];
              const perProvider = keyProviders[harness].length > 1;
              const label = perProvider ? `${name} · ${providerName(provider)}` : name;
              return (
                <li
                  key={`${harness}:${provider}`}
                  aria-label={label}
                  data-provider={provider}
                  className="flex flex-wrap items-center justify-between gap-3 py-3"
                >
                  <div className="min-w-0 space-y-0.5">
                    <p className="font-medium">
                      {name}
                      {perProvider && (
                        <span className="ms-2 text-sm font-normal text-muted-foreground">
                          {providerName(provider)}
                        </span>
                      )}
                    </p>
                    <p className="text-sm text-muted-foreground wrap-anywhere">
                      {key ? setBy(key) : t`No key`}
                    </p>
                    {key && usedBy(key) && (
                      <p className="text-sm wrap-anywhere" data-key-workers>
                        {usedBy(key)}
                      </p>
                    )}
                  </div>
                  {editable && (
                    <div className="flex flex-wrap gap-1">
                      <Button
                        variant="outline"
                        size="sm"
                        onClick={(event) =>
                          open({ kind: "set", harness, provider, key }, event.currentTarget)
                        }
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
            }),
          )}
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
              provider={action.provider}
              current={action.key}
              busy={busy}
              error={error}
              onSubmit={(apiKey) =>
                void write(
                  () => api.setKey(action.harness, action.provider, apiKey),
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
                  {keyProviders[action.key.harness].length > 1 ? (
                    <Trans>
                      Remove the organization's {providerName(action.key.provider)} key for{" "}
                      {harnessNames[action.key.harness]}. Its teams whose lead's model is{" "}
                      {providerName(action.key.provider)}'s can no longer run on workers that are
                      not signed in.
                    </Trans>
                  ) : (
                    <Trans>
                      Remove the organization's {harnessNames[action.key.harness]} key. Workers that
                      are not signed in to {harnessNames[action.key.harness]} can no longer run its
                      teams.
                    </Trans>
                  )}
                </DialogDescription>
              </DialogHeader>
              {usedBy(action.key) && (
                <p className="text-sm" data-key-workers>
                  {(onKey(action.key.harness)?.length ?? 0) > 0
                    ? `${usedBy(action.key)} ${t`Runs that need it wait until a key is set or the worker is signed in.`}`
                    : usedBy(action.key)}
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
                      () => api.deleteKey(action.key.harness, action.key.provider),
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
  provider,
  current,
  busy,
  error,
  onSubmit,
}: {
  harness: Harness;
  provider: string;
  current?: OrganizationKey;
  busy: boolean;
  error: string;
  onSubmit: (apiKey: string) => void;
}) {
  const { t } = useLingui();
  const keyInput = useRef<HTMLInputElement>(null);
  const [validation, setValidation] = useState("");
  const name = harnessNames[harness];
  const perProvider = keyProviders[harness].length > 1;
  const company = providerName(provider);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const apiKey = keyInput.current?.value ?? "";
    if (keyInput.current) keyInput.current.value = "";
    if (busy) return;
    if (!apiKey || apiKey.includes("\0") || new TextEncoder().encode(apiKey).length > 65536) {
      setValidation(t`Enter an API key between 1 byte and 64 KiB with no null characters.`);
      keyInput.current?.focus();
      return;
    }
    setValidation("");
    onSubmit(apiKey);
  }

  return (
    <form method="post" autoComplete="off" onSubmit={submit} className="grid gap-4">
      <DialogHeader>
        <DialogTitle>
          {perProvider
            ? current
              ? t`Replace the ${company} key for ${name}`
              : t`Add a ${company} key for ${name}`
            : current
              ? t`Replace the ${name} key`
              : t`Add a ${name} key`}
        </DialogTitle>
        <DialogDescription>
          <Trans>Stored encrypted. Gremlet never shows it again.</Trans>
        </DialogDescription>
      </DialogHeader>
      <p className="text-sm">
        <Trans>Provider</Trans>: <Badge variant="outline">{provider}</Badge>
      </p>
      {perProvider && (
        <p className="text-sm text-muted-foreground">
          <Trans>
            {name} runs use it when the team lead's model is {company}'s. A key for another provider
            is set in its own row.
          </Trans>
        </p>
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
