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
import { Input } from "@gremlet/ui/components/input";
import { Trans, useLingui } from "@lingui/react/macro";
import { type FormEvent, useContext, useId, useRef, useState } from "react";
import { ApiSessionContext } from "../api-session";
import { useCompany } from "../company/queries";
import { type Account, type UnofficialLogins, useAccounts, type Worker } from "./account-queries";
import { SignInTerminal } from "./sign-in-terminal";

const harnesses = {
  claude_code: "Claude Code",
  codex: "Codex CLI",
  oh_my_pi: "oh-my-pi",
};

type AccountActions = ReturnType<typeof useAccounts>;
type Action = { kind: "add" } | { kind: "notice" | "sign-in" | "delete"; accountId: string };
const fieldClass =
  "h-8 w-full rounded-lg border border-input bg-background px-2.5 py-1 text-base outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 md:text-sm";

export function WorkerAccounts({ worker }: { worker: Worker }) {
  const company = useCompany();
  if (!company.scope) return null;
  return <AccountsPanel key={JSON.stringify([company.scope, worker.id])} worker={worker} />;
}

export function AccountsSettings() {
  const company = useCompany();
  if (!company.scope) return null;
  return <AccountsPanel key={JSON.stringify(company.scope)} />;
}

function needsNotice(account: Account) {
  return (
    account.kind === "subscription" &&
    (account.blocked === "needs_acknowledgement" ||
      !account.notice ||
      account.acknowledged_version !== account.notice.version)
  );
}

function canReadNotice(account: Account, policy?: UnofficialLogins) {
  return (
    needsNotice(account) &&
    account.blocked !== "unofficial_client_forbidden" &&
    (account.official_client || policy === "allowed")
  );
}

function AccountsPanel({ worker }: { worker?: Worker }) {
  const { t } = useLingui();
  const company = useCompany();
  const session = useContext(ApiSessionContext);
  const api = useAccounts();
  const { accounts, settings } = api;
  const headingId = useId();
  const addButton = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef<HTMLElement>(null);
  const [action, setAction] = useState<Action>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const selected =
    action && "accountId" in action
      ? accounts.data?.find((account) => account.id === action.accountId)
      : undefined;
  const policy = settings.isError ? undefined : settings.data;
  const canUseWorker =
    worker?.status === "online" &&
    !worker.revoked_at &&
    (!worker.owner_member_id || worker.owner_member_id === session?.memberId);
  const canSignIn = (account: Account) =>
    canUseWorker &&
    !accounts.isError &&
    account.kind === "subscription" &&
    account.blocked == null &&
    !needsNotice(account) &&
    (account.official_client || policy === "allowed");

  function open(next: Action, trigger: HTMLElement) {
    returnFocus.current = trigger;
    setError("");
    setAction(next);
  }

  async function write(operation: () => Promise<Action | undefined>, failure: string) {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      const next = await operation();
      await api.refreshAccounts();
      setAction(next);
    } catch {
      void api.refreshAccounts();
      void api.refreshSettings();
      setError(failure);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="space-y-4">
      <section
        aria-labelledby={headingId}
        className="space-y-4 rounded-xl border bg-card p-4 sm:p-5"
      >
        <header className="flex flex-wrap items-start justify-between gap-3">
          <div className="max-w-prose space-y-1">
            <h2 id={headingId} className="font-display text-2xl tracking-tight">
              {worker ? t`Harness accounts` : t`My harness accounts`}
            </h2>
            <p className="text-sm text-muted-foreground">
              <Trans>
                Only your accounts are shown. A subscription login stays on the worker where you
                sign in; an API key works on any worker that runs its harness.
              </Trans>
            </p>
          </div>
          {!accounts.isPending && !accounts.isError && (
            <Button
              ref={addButton}
              size="sm"
              onClick={(event) => open({ kind: "add" }, event.currentTarget)}
            >
              <Trans>Add account</Trans>
            </Button>
          )}
        </header>
        {worker && !canUseWorker && (
          <p className="text-sm text-muted-foreground">
            <Trans>Sign in on an online organization worker or an online worker you own.</Trans>
          </p>
        )}
        {accounts.isError ? (
          <div className="flex flex-wrap items-center gap-3">
            <p role="alert" className="text-sm">
              <Trans>Could not load your accounts.</Trans>
            </p>
            <Button variant="outline" size="sm" onClick={() => void accounts.refetch()}>
              <Trans>Try again</Trans>
            </Button>
          </div>
        ) : accounts.isPending ? (
          <p role="status" className="text-sm text-muted-foreground">
            <Trans>Loading accounts…</Trans>
          </p>
        ) : accounts.data.length === 0 ? (
          <p className="border-t pt-3 text-sm text-muted-foreground">
            <Trans>You have not added a harness account yet.</Trans>
          </p>
        ) : (
          <ul className="divide-y border-t">
            {accounts.data.map((account) => {
              const presence = account.presence.find((entry) => entry.worker_id === worker?.id);
              const state =
                account.blocked === "unofficial_client_forbidden" ||
                (account.kind === "subscription" &&
                  !account.official_client &&
                  policy === "forbidden")
                  ? t`Blocked by organization policy`
                  : needsNotice(account)
                    ? t`Needs provider notice acknowledgement`
                    : account.kind === "api_key"
                      ? t`Works on any worker`
                      : !worker
                        ? t`Sign in on each worker you use`
                        : presence?.state === "signed_in"
                          ? t`Signed in here`
                          : presence?.state === "expired"
                            ? t`Sign-in expired`
                            : presence?.state === "unknown"
                              ? t`Sign-in status unknown`
                              : t`Needs sign-in`;
              return (
                <li
                  key={account.id}
                  className="flex flex-wrap items-center justify-between gap-3 py-3"
                >
                  <div className="min-w-0 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-medium wrap-anywhere">{account.label}</span>
                      {account.kind === "subscription" && !account.official_client && (
                        <Badge variant="outline">
                          <Trans>At own risk</Trans>
                        </Badge>
                      )}
                    </div>
                    <p className="text-xs text-muted-foreground">
                      {harnesses[account.harness]} · {account.provider} ·{" "}
                      {account.kind === "api_key" ? t`API key` : t`Subscription`}
                    </p>
                    <p className="text-sm">{state}</p>
                  </div>
                  <div className="flex flex-wrap gap-1">
                    {account.notice && canReadNotice(account, policy) && (
                      <Button
                        variant="outline"
                        size="sm"
                        onClick={(event) =>
                          open({ kind: "notice", accountId: account.id }, event.currentTarget)
                        }
                      >
                        <Trans>Read provider notice</Trans>
                      </Button>
                    )}
                    {canSignIn(account) && presence?.state !== "signed_in" && (
                      <Button
                        variant="outline"
                        size="sm"
                        onClick={(event) =>
                          open({ kind: "sign-in", accountId: account.id }, event.currentTarget)
                        }
                      >
                        <Trans>Sign in</Trans>
                      </Button>
                    )}
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={(event) =>
                        open({ kind: "delete", accountId: account.id }, event.currentTarget)
                      }
                    >
                      <Trans>Delete account</Trans>
                    </Button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>
      {!worker && (
        <UnofficialClientSettings
          api={api}
          editable={company.role === "owner" || company.role === "admin"}
        />
      )}
      <Dialog
        open={Boolean(action)}
        onOpenChange={(open) => {
          if (!open && !busy) setAction(undefined);
        }}
      >
        <DialogContent
          className={
            action?.kind === "sign-in"
              ? "max-h-[90dvh] overflow-y-auto sm:max-w-3xl"
              : "max-h-[90dvh] overflow-y-auto sm:max-w-lg"
          }
          showCloseButton={!busy}
          finalFocus={() =>
            returnFocus.current?.isConnected ? returnFocus.current : addButton.current
          }
        >
          {action?.kind === "add" && (
            <AddAccountForm policy={policy} busy={busy} error={error} api={api} write={write} />
          )}
          {action?.kind === "notice" &&
            (selected?.notice && canReadNotice(selected, policy) && !accounts.isError ? (
              <NoticeForm
                key={JSON.stringify([selected.id, selected.notice])}
                account={selected}
                notice={selected.notice}
                api={api}
                busy={busy}
                error={error}
                write={write}
              />
            ) : (
              <DialogHeader>
                <DialogTitle>
                  <Trans>Provider notice unavailable</Trans>
                </DialogTitle>
                <DialogDescription>
                  {error || t`Close this dialog and check the account’s current status.`}
                </DialogDescription>
              </DialogHeader>
            ))}
          {action?.kind === "sign-in" && (
            <>
              <DialogHeader>
                <DialogTitle>
                  <Trans>Sign in to a harness</Trans>
                </DialogTitle>
                <DialogDescription>
                  {selected && worker && canSignIn(selected)
                    ? t`Sign in to ${selected.label} on ${worker.hostname}. This login stays on this worker.`
                    : t`This account cannot sign in on this worker right now.`}
                </DialogDescription>
              </DialogHeader>
              {selected && worker && canSignIn(selected) && (
                <SignInTerminal
                  accountId={selected.id}
                  workerId={worker.id}
                  harness={selected.harness}
                  provider={selected.provider}
                />
              )}
            </>
          )}
          {action?.kind === "delete" && selected && (
            <>
              <DialogHeader>
                <DialogTitle>
                  <Trans>Delete account</Trans>
                </DialogTitle>
                <DialogDescription>
                  {selected.kind === "api_key"
                    ? t`Delete ${selected.label} and its stored API key. New runs will no longer use it.`
                    : t`Delete ${selected.label} from Gremlet. New runs will no longer use it. This does not sign you out of the provider on any worker.`}
                </DialogDescription>
              </DialogHeader>
              <FormError error={error} />
              <DialogFooter>
                <Cancel busy={busy} />
                <Button
                  variant="destructive"
                  disabled={busy}
                  onClick={() =>
                    void write(async () => {
                      await api.deleteAccount(selected.id);
                      return undefined;
                    }, t`Could not delete the account.`)
                  }
                >
                  <Trans>Delete account</Trans>
                </Button>
              </DialogFooter>
            </>
          )}
          {action?.kind === "delete" && !selected && (
            <DialogHeader>
              <DialogTitle>
                <Trans>Account unavailable</Trans>
              </DialogTitle>
              <DialogDescription>
                <Trans>Close this dialog and check your current accounts.</Trans>
              </DialogDescription>
            </DialogHeader>
          )}
        </DialogContent>
      </Dialog>
    </div>
  );
}

type WriteForm = {
  api: AccountActions;
  busy: boolean;
  error: string;
  write: (operation: () => Promise<Action | undefined>, failure: string) => Promise<void>;
};

function AddAccountForm({
  api,
  busy,
  error,
  policy,
  write,
}: WriteForm & { policy?: UnofficialLogins }) {
  const { t } = useLingui();
  const [harness, setHarness] = useState<Account["harness"]>("claude_code");
  const [kind, setKind] = useState<Account["kind"]>("subscription");
  const [validation, setValidation] = useState("");
  const labelId = useId();
  const providerId = useId();
  const labelInput = useRef<HTMLInputElement>(null);
  const providerInput = useRef<HTMLInputElement>(null);
  const keyInput = useRef<HTMLInputElement>(null);
  const unavailable = harness === "oh_my_pi" && policy !== "allowed";

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const apiKey = keyInput.current?.value ?? "";
    if (keyInput.current) keyInput.current.value = "";
    if (busy || (kind === "subscription" && unavailable)) return;
    const label = labelInput.current?.value.trim() ?? "";
    const provider = providerInput.current?.value ?? "";
    if (!label || [...label].length > 100) {
      setValidation(t`Enter an account label between 1 and 100 characters.`);
      labelInput.current?.focus();
      return;
    }
    if (harness === "oh_my_pi" && !/^[a-z][a-z0-9-]{0,39}$/.test(provider)) {
      setValidation(
        t`Enter a provider using 1 to 40 lowercase letters, digits, or hyphens, starting with a letter.`,
      );
      providerInput.current?.focus();
      return;
    }
    if (
      kind === "api_key" &&
      (!apiKey || apiKey.includes("\0") || new TextEncoder().encode(apiKey).length > 65536)
    ) {
      setValidation(t`Enter an API key between 1 byte and 64 KiB with no null characters.`);
      keyInput.current?.focus();
      return;
    }
    setValidation("");
    const details = { harness, label, provider: harness === "oh_my_pi" ? provider : undefined };
    if (kind === "api_key") {
      void write(async () => {
        await api.addApiKey(details, apiKey);
        return undefined;
      }, t`Could not save the API key. Enter it again to retry.`);
    } else {
      void write(async () => {
        const accountId = await api.addSubscription(details);
        return accountId ? { kind: "notice", accountId } : undefined;
      }, t`Could not add the subscription account. Check the organization policy and use a unique account label.`);
    }
  }

  return (
    <form method="post" autoComplete="off" onSubmit={submit} className="grid gap-4">
      <DialogHeader>
        <DialogTitle>
          <Trans>Add account</Trans>
        </DialogTitle>
        <DialogDescription>
          <Trans>Add a personal subscription or API key for one harness.</Trans>
        </DialogDescription>
      </DialogHeader>
      <div className="grid gap-3">
        <label className="grid gap-1.5" htmlFor={labelId}>
          <span>
            <Trans>Account label</Trans>
          </span>
          <Input ref={labelInput} id={labelId} required disabled={busy} />
        </label>
        <label className="grid gap-1.5">
          <span>
            <Trans>Harness</Trans>
          </span>
          <select
            className={fieldClass}
            value={harness}
            disabled={busy}
            onChange={(event) => {
              const next = event.currentTarget.value as Account["harness"];
              setHarness(next);
              if (next === "oh_my_pi" && policy !== "allowed") setKind("api_key");
            }}
          >
            {Object.entries(harnesses).map(([id, label]) => (
              <option key={id} value={id}>
                {label}
              </option>
            ))}
          </select>
        </label>
        <label className="grid gap-1.5">
          <span>
            <Trans>Account type</Trans>
          </span>
          <select
            className={fieldClass}
            value={kind}
            disabled={busy}
            onChange={(event) => setKind(event.currentTarget.value as Account["kind"])}
          >
            <option value="subscription" disabled={unavailable}>{t`Subscription`}</option>
            <option value="api_key">{t`API key`}</option>
          </select>
        </label>
        {unavailable && (
          <p className="text-sm text-muted-foreground">
            {policy === "forbidden"
              ? t`This organization forbids subscription logins through unofficial clients. You can still use an API key.`
              : t`The organization policy could not be confirmed. You can still use an API key.`}
          </p>
        )}
        {harness === "oh_my_pi" && (
          <label className="grid gap-1.5" htmlFor={providerId}>
            <span>
              <Trans>Provider</Trans>
            </span>
            <Input
              ref={providerInput}
              id={providerId}
              placeholder="openai"
              required
              disabled={busy}
              spellCheck={false}
              autoCapitalize="off"
            />
          </label>
        )}
        {kind === "api_key" && (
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
        )}
      </div>
      <FormError error={validation || error} />
      <DialogFooter>
        <Cancel busy={busy} />
        <Button type="submit" disabled={busy || (kind === "subscription" && unavailable)}>
          <Trans>Save account</Trans>
        </Button>
      </DialogFooter>
    </form>
  );
}

function NoticeForm({
  account,
  notice,
  api,
  busy,
  error,
  write,
}: WriteForm & { account: Account; notice: NonNullable<Account["notice"]> }) {
  const { t } = useLingui();
  const [read, setRead] = useState(false);
  const [confirmation, setConfirmation] = useState("");
  const confirmationId = useId();
  const risk = notice.kind === "risk";
  const expected = notice.confirmation;
  const confirmed = read && (!risk || (Boolean(expected) && expected === confirmation));

  return (
    <form
      className="grid gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        if (!confirmed || busy) return;
        void write(async () => {
          await api.acknowledge({
            account_id: account.id,
            notice_version: notice.version,
            confirmation: risk ? confirmation : undefined,
          });
          return undefined;
        }, t`Could not acknowledge the notice. Check whether it has changed and try again.`);
      }}
    >
      <DialogHeader>
        <DialogTitle>{risk ? t`Provider risk warning` : t`Provider terms`}</DialogTitle>
        <DialogDescription>{t`${account.label} · Notice version ${notice.version}`}</DialogDescription>
      </DialogHeader>
      <p className="rounded-lg border bg-muted/30 p-3 text-sm whitespace-pre-wrap">{notice.text}</p>
      <label className="flex items-start gap-2">
        <input
          type="checkbox"
          className="mt-0.5 accent-primary"
          checked={read}
          disabled={busy}
          onChange={(event) => setRead(event.currentTarget.checked)}
        />
        <span>
          <Trans>I have read this notice and this is my own account.</Trans>
        </span>
      </label>
      {risk && (
        <div className="grid gap-1.5">
          <label htmlFor={confirmationId}>
            <Trans>Provider confirmation</Trans>
          </label>
          <Input
            id={confirmationId}
            aria-describedby={`${confirmationId}-hint`}
            value={confirmation}
            disabled={busy}
            onChange={(event) => setConfirmation(event.currentTarget.value)}
            autoCapitalize="off"
            spellCheck={false}
          />
          <span
            id={`${confirmationId}-hint`}
            className="text-xs text-muted-foreground"
          >{t`Type ${expected ?? account.provider} exactly to accept the risk.`}</span>
        </div>
      )}
      <FormError error={error} />
      <DialogFooter>
        <Cancel busy={busy} />
        <Button type="submit" disabled={busy || !confirmed}>
          <Trans>Acknowledge notice</Trans>
        </Button>
      </DialogFooter>
    </form>
  );
}

function UnofficialClientSettings({ api, editable }: { api: AccountActions; editable: boolean }) {
  const { t } = useLingui();
  const headingId = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const { settings } = api;
  const allowed = settings.data === "allowed";

  async function toggle() {
    if (!editable || busy || settings.isError || !settings.data) return;
    setBusy(true);
    setError("");
    try {
      await api.updateSettings(allowed ? "forbidden" : "allowed");
      await Promise.all([api.refreshSettings(), api.refreshAccounts()]);
    } catch {
      setError(t`Could not update the organization policy.`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-labelledby={headingId} className="space-y-3 rounded-xl border bg-card p-4 sm:p-5">
      <h2 id={headingId} className="font-display text-2xl tracking-tight">
        <Trans>Unofficial clients</Trans>
      </h2>
      <p className="max-w-prose text-sm text-muted-foreground">
        <Trans>
          Forbidding unofficial clients blocks subscription accounts like oh-my-pi from being added,
          signed in, or used for new runs. Existing worker logins, runs already underway, and API
          keys are unaffected.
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
      <FormError error={error} />
    </section>
  );
}

function FormError({ error }: { error: string }) {
  return error ? (
    <p role="alert" className="text-sm text-destructive">
      {error}
    </p>
  ) : null;
}

function Cancel({ busy }: { busy: boolean }) {
  return (
    <DialogClose render={<Button type="button" variant="outline" disabled={busy} />}>
      <Trans>Cancel</Trans>
    </DialogClose>
  );
}
