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
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link, useRouterState } from "@tanstack/react-router";
import { useContext, useEffect, useId, useRef, useState } from "react";
import { ApiSessionContext } from "../api-session";
import type { Worker } from "../company/workspace/queries";
import {
  type Harness,
  harnessNames,
  type Notice,
  useLoginActions,
  useOrganizationKeyCoverage,
  useOrganizationKeys,
  useUnofficialLogins,
  useWorkerLogins,
  type WorkerLogin,
} from "./login-queries";
import { SignInTerminal } from "./sign-in-terminal";

type Action =
  | { kind: "sign-in" | "use"; harness: Harness; provider?: string }
  | { kind: "terminal"; harness: Harness; provider?: string }
  | { kind: "stop"; login: WorkerLogin };

const windowNames: Record<string, ReturnType<typeof msg>> = {
  five_hour: msg`the 5-hour window`,
  weekly: msg`the weekly window`,
  seven_day: msg`the 7-day window`,
};

const fieldClass =
  "h-8 w-full rounded-lg border border-input bg-background px-2.5 py-1 text-base outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 md:text-sm";

export function WorkerLogins({ worker }: { worker: Worker }) {
  const { t, i18n } = useLingui();
  const session = useContext(ApiSessionContext);
  const logins = useWorkerLogins(worker.id);
  const keys = useOrganizationKeys();
  const coverage = useOrganizationKeyCoverage(worker.id);
  const keysKnown = keys.isSuccess || coverage.data !== undefined;
  const policy = useUnofficialLogins();
  const api = useLoginActions();
  const headingId = useId();
  const returnFocus = useRef<HTMLElement>(null);
  const [action, setAction] = useState<Action>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [stopped, setStopped] = useState("");
  const [chooseError, setChooseError] = useState("");
  const time = new Intl.DateTimeFormat(i18n.locale, { dateStyle: "medium", timeStyle: "short" });
  const shared = !worker.owner_member_id;
  const canManage = shared
    ? session?.role === "owner" || session?.role === "admin"
    : worker.owner_member_id === session?.memberId;
  const online = worker.status === "online" && !worker.revoked_at;
  const target = useRouterState({ select: (state) => state.location.hash.replace(/^#/, "") });
  const needed = target.startsWith("provider-") ? target.slice("provider-".length) : "";
  const loaded = logins.isSuccess;
  useEffect(() => {
    if (!loaded || (target !== "logins" && !needed)) return;
    (document.getElementById(target) ?? document.getElementById("logins"))?.scrollIntoView({
      block: "start",
    });
  }, [loaded, target, needed]);
  const harnesses = [
    ...new Set<Harness>([
      ...worker.harnesses.map(({ harness }) => harness),
      ...(logins.data ?? []).map(({ harness }) => harness),
    ]),
  ];

  function orgKey(harness: Harness): { provider?: string } | undefined {
    if (!keys.isSuccess) return coverage.data?.[harness] ? {} : undefined;
    const providers = keys.data
      .filter((entry) => entry.harness === harness)
      .map((entry) => entry.provider);
    if (providers.length === 0) return undefined;
    return {
      provider: new Intl.ListFormat(i18n.locale, { style: "long", type: "disjunction" }).format(
        providers,
      ),
    };
  }

  function open(next: Action, trigger: HTMLElement) {
    returnFocus.current = trigger;
    setError("");
    setChooseError("");
    setStopped("");
    setAction(next);
  }

  function providerState(login: WorkerLogin) {
    if (login.chosen) return t`In use`;
    if (login.state === "expired") return t`Sign-in expired`;
    if (login.state === "unknown") return t`Sign-in state unknown`;
    if (login.state !== "signed_in") return t`Not signed in`;
    return login.acknowledged ? t`Notice read` : t`Notice not read yet`;
  }

  async function choose(login: WorkerLogin) {
    if (busy) return;
    setBusy(true);
    setError("");
    setStopped("");
    try {
      await api.choose({ worker_id: worker.id, harness: login.harness, provider: login.provider });
      setStopped(t`Gremlet now uses the ${login.provider} login on ${worker.name}.`);
    } catch {
      setChooseError(t`Could not use the ${login.provider} login. Try again.`);
    } finally {
      setBusy(false);
      void api.refresh("worker-logins", worker.id);
    }
  }

  function describe(harness: Harness, login?: WorkerLogin) {
    if (harness === "oh_my_pi" && worker.container_runtime) {
      const key = orgKey(harness);
      if (!key) return t`Login not used here · runs wait for an organization key`;
      return key.provider
        ? t`Login not used here · runs use the organization's ${key.provider} API key`
        : t`Login not used here · runs use the organization's API key`;
    }
    const limited = login?.limited_until && Date.parse(login.limited_until) > Date.now();
    if (login && limited && login.limited_until)
      return t`Limited until ${time.format(new Date(login.limited_until))}`;
    if (login?.blocked === "unofficial_client_forbidden")
      return t`Not used: this organization forbids subscription logins through unofficial clients`;
    if (login?.state === "signed_in" && !login.acknowledged)
      return t`Signed in on this computer · not used by Gremlet yet`;
    if (login?.state === "signed_in")
      return login.provider ? t`Signed in · ${login.provider}` : t`Signed in`;
    if (login?.state === "expired") return t`Sign-in expired`;
    if (login?.state === "unknown") return t`Sign-in state unknown`;
    const key = orgKey(harness);
    if (key)
      return key.provider
        ? t`Not signed in · runs use the organization's ${key.provider} API key`
        : t`Not signed in · runs use the organization's API key`;
    return keysKnown ? t`Not signed in · nothing can run` : t`Not signed in`;
  }

  function explain(harness: Harness, login?: WorkerLogin) {
    const name = harnessNames[harness];
    const key = orgKey(harness);
    if (harness === "oh_my_pi" && worker.container_runtime) {
      const runs = !key
        ? t`Its runs here wait until the organization has a key for it.`
        : key.provider
          ? t`Its runs here use the organization's ${key.provider} API key.`
          : t`Its runs here use the organization's API key.`;
      return `${t`${worker.name} runs attempts in containers, and ${name}'s login is never used in one.`} ${runs}`;
    }
    if (!login || login.state === "signed_out") return undefined;
    const until = !key
      ? t`Until then nothing can run ${name} here.`
      : key.provider
        ? t`Until then runs use the organization's ${key.provider} API key.`
        : t`Until then runs use the organization's API key.`;
    if (login.blocked === "unofficial_client_forbidden") {
      if (!key)
        return t`The login stays on this computer. Nothing new can run ${name} here until the organization has a key for it.`;
      return key.provider
        ? t`The login stays on this computer. New runs of ${name} here use the organization's ${key.provider} API key.`
        : t`The login stays on this computer. New runs of ${name} here use the organization's API key.`;
    }
    if (login.limited_until && Date.parse(login.limited_until) > Date.now()) {
      const at = time.format(new Date(login.limited_until));
      return t`Runs that need this login wait and start again by themselves at ${at}. The organization's key is never used in its place.`;
    }
    if (login.state === "expired")
      return `${t`${name} was signed in on ${worker.name} and no longer is.`} ${until}`;
    if (login.state === "unknown")
      return `${t`${worker.name} could not read this login when it last checked. Signing in again settles it.`} ${until}`;
    if (!login.acknowledged)
      return `${t`Gremlet uses this login once its notice is read.`} ${until}`;
    const shares = login.limits.flatMap((limit) => {
      if (limit.used_fraction === null || limit.used_fraction === undefined) return [];
      const share = Math.round(limit.used_fraction * 100);
      const named = windowNames[limit.window];
      const window = named ? i18n._(named) : t`the ${limit.window.replaceAll("_", " ")} window`;
      const seen = time.format(new Date(limit.observed_at));
      if (!limit.resets_at) return [t`${share}% of ${window} (seen ${seen})`];
      const resets = time.format(new Date(limit.resets_at));
      return [t`${share}% of ${window} · resets ${resets} (seen ${seen})`];
    });
    return shares.length > 0 ? `${shares.join("; ")}.` : t`No limit seen yet.`;
  }

  return (
    <section id="logins" aria-labelledby={headingId} className="scroll-mt-4 space-y-3">
      <div className="space-y-1">
        <h2 id={headingId} className="font-display text-2xl tracking-tight">
          <Trans>Harnesses and their logins</Trans>
        </h2>
        <p className="max-w-prose text-sm text-muted-foreground">
          {shared
            ? t`Every team that runs here uses this worker's login for its harness.`
            : t`Only the owner's runs use this worker's logins.`}{" "}
          <Trans>
            A login stays where the harness keeps it on this computer and also works outside
            Gremlet.
          </Trans>
        </p>
      </div>
      {logins.isError ? (
        <div className="flex flex-wrap items-center gap-3">
          <p role="alert" className="text-sm">
            <Trans>Could not load this worker's logins.</Trans>
          </p>
          <Button variant="outline" size="sm" onClick={() => void logins.refetch()}>
            <Trans>Try again</Trans>
          </Button>
        </div>
      ) : logins.isPending ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading logins…</Trans>
        </p>
      ) : harnesses.length === 0 ? (
        <p className="rounded-lg border bg-card p-4 text-sm text-muted-foreground">
          <Trans>This worker has not reported any harness.</Trans>
        </p>
      ) : (
        <ul aria-label={t`Harnesses`} className="divide-y rounded-lg border bg-card">
          {harnesses.map((harness) => {
            const own = logins.data.filter((entry) => entry.harness === harness);
            const login =
              own.find((entry) => entry.chosen) ??
              own.find((entry) => entry.acknowledged) ??
              own.find((entry) => entry.state === "signed_in") ??
              own[0];
            const providers = harness === "oh_my_pi" && !worker.container_runtime ? own : [];
            const versions = worker.harnesses.find((entry) => entry.harness === harness)?.versions;
            const forbidden =
              login?.blocked === "unofficial_client_forbidden" ||
              (harness === "oh_my_pi" && policy.data === "forbidden");
            const usable = login?.state === "signed_in";
            const containerOnly = harness === "oh_my_pi" && worker.container_runtime;
            const name = harnessNames[harness];
            return (
              <li
                key={harness}
                aria-label={name}
                className="flex flex-wrap items-center justify-between gap-3 px-4 py-3"
              >
                <div className="min-w-0 space-y-0.5">
                  <p className="font-medium">
                    {name}
                    {versions?.length ? (
                      <span className="ms-2 text-xs font-normal text-muted-foreground">
                        {versions.join(", ")}
                      </span>
                    ) : null}
                    {login &&
                      !login.official_client &&
                      login.state !== "signed_out" &&
                      !containerOnly && (
                        <Badge
                          variant="outline"
                          className="ms-2 border-status-needs-you/60 text-status-needs-you"
                          title={t`${name} is not this provider's official client.`}
                          data-own-risk
                        >
                          <Trans>At own risk</Trans>
                        </Badge>
                      )}
                  </p>
                  <p className="text-sm wrap-anywhere">{describe(harness, login)}</p>
                  {explain(harness, login) && (
                    <p
                      className="text-xs text-muted-foreground wrap-anywhere"
                      data-login-detail
                      data-container-only={containerOnly || undefined}
                    >
                      {explain(harness, login)}
                    </p>
                  )}
                  {(!login || login.state === "signed_out" || forbidden || containerOnly) &&
                    keys.isSuccess &&
                    !keys.data.some((entry) => entry.harness === harness) && (
                      <Link
                        to="/settings/api-keys"
                        className="text-xs text-link underline-offset-4 hover:underline"
                      >
                        <Trans>Set the organization's key for {name}</Trans>
                      </Link>
                    )}
                  {providers.length > 0 && (
                    <div className="space-y-1 pt-1">
                      <p className="text-xs text-muted-foreground">
                        <Trans>
                          {name} keeps a login per provider on this computer, each with its own
                          notice. Gremlet uses the chosen one and never changes the choice by
                          itself: a team whose models are another provider's runs on the
                          organization's key for that provider, or waits when there is none.
                        </Trans>
                      </p>
                      <ul aria-label={t`${name} providers`} className="divide-y rounded-md border">
                        {providers.map((entry) => (
                          <li
                            key={entry.provider}
                            id={`provider-${entry.provider}`}
                            data-provider={entry.provider}
                            className={`flex scroll-mt-4 flex-wrap items-center justify-between gap-2 px-2.5 py-1.5${entry.provider === needed ? " bg-accent" : ""}`}
                          >
                            <span className="min-w-0 text-sm wrap-anywhere">
                              <span className="font-mono">{entry.provider}</span>
                              {entry.provider === needed && (
                                <Badge variant="outline" className="ms-2" data-needed>
                                  <Trans>A waiting team needs it</Trans>
                                </Badge>
                              )}
                              <span className="text-muted-foreground" data-provider-state>
                                {" · "}
                                {providerState(entry)}
                              </span>
                            </span>
                            {canManage && !forbidden && (
                              <span className="flex flex-wrap gap-1">
                                {entry.acknowledged &&
                                  !entry.chosen &&
                                  entry.state === "signed_in" && (
                                    <Button
                                      variant="outline"
                                      size="sm"
                                      disabled={busy}
                                      onClick={() => void choose(entry)}
                                    >
                                      <Trans>Use this login</Trans>
                                    </Button>
                                  )}
                                {!entry.acknowledged && entry.state === "signed_in" && (
                                  <Button
                                    variant="outline"
                                    size="sm"
                                    disabled={!online}
                                    onClick={(event) =>
                                      open(
                                        { kind: "use", harness, provider: entry.provider },
                                        event.currentTarget,
                                      )
                                    }
                                  >
                                    <Trans>Read the notice</Trans>
                                  </Button>
                                )}
                                {entry.state !== "signed_in" && (
                                  <Button
                                    variant="outline"
                                    size="sm"
                                    disabled={!online}
                                    onClick={(event) =>
                                      open(
                                        { kind: "sign-in", harness, provider: entry.provider },
                                        event.currentTarget,
                                      )
                                    }
                                  >
                                    <Trans>Sign in</Trans>
                                  </Button>
                                )}
                                {entry.acknowledged && (
                                  <Button
                                    variant="ghost"
                                    size="sm"
                                    onClick={(event) =>
                                      open({ kind: "stop", login: entry }, event.currentTarget)
                                    }
                                  >
                                    <Trans>Stop using</Trans>
                                  </Button>
                                )}
                              </span>
                            )}
                          </li>
                        ))}
                      </ul>
                      {needed && !providers.some((entry) => entry.provider === needed) && (
                        <p className="text-xs text-muted-foreground" data-needed>
                          <Trans>
                            A waiting team needs <span className="font-mono">{needed}</span>, and{" "}
                            {worker.name} has no login for it yet.
                          </Trans>
                        </p>
                      )}
                    </div>
                  )}
                </div>
                {canManage && (
                  <div className="flex flex-wrap gap-1">
                    {usable &&
                      !login.acknowledged &&
                      !forbidden &&
                      !containerOnly &&
                      providers.length === 0 && (
                        <Button
                          variant="outline"
                          size="sm"
                          disabled={!online}
                          onClick={(event) => open({ kind: "use", harness }, event.currentTarget)}
                        >
                          <Trans>Use this login</Trans>
                        </Button>
                      )}
                    {!usable && !forbidden && !containerOnly && providers.length === 0 && (
                      <Button
                        variant="outline"
                        size="sm"
                        disabled={!online}
                        onClick={(event) => open({ kind: "sign-in", harness }, event.currentTarget)}
                      >
                        <Trans>Sign in</Trans>
                      </Button>
                    )}
                    {providers.length > 0 && !forbidden && (
                      <Button
                        variant="outline"
                        size="sm"
                        disabled={!online}
                        onClick={(event) => open({ kind: "sign-in", harness }, event.currentTarget)}
                      >
                        <Trans>Sign in to another provider</Trans>
                      </Button>
                    )}
                    {login?.acknowledged && providers.length === 0 && (
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={(event) => open({ kind: "stop", login }, event.currentTarget)}
                      >
                        <Trans>Stop using</Trans>
                      </Button>
                    )}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {canManage && !online && harnesses.length > 0 && (
        <p className="text-sm text-muted-foreground">
          <Trans>Signing in needs this worker online.</Trans>
        </p>
      )}
      {!canManage && (
        <p className="text-sm text-muted-foreground">
          {shared
            ? t`Owners and admins manage this worker's logins.`
            : t`Only this worker's owner manages its logins.`}
        </p>
      )}
      {stopped && (
        <p role="status" className="text-sm">
          {stopped}
        </p>
      )}
      {chooseError && (
        <p role="alert" className="text-sm text-destructive">
          {chooseError}
        </p>
      )}
      <Dialog
        open={Boolean(action)}
        onOpenChange={(next) => {
          if (!next && !busy) setAction(undefined);
        }}
      >
        <DialogContent
          className={
            action?.kind === "terminal"
              ? "max-h-[90dvh] overflow-y-auto sm:max-w-3xl"
              : "max-h-[90dvh] overflow-y-auto sm:max-w-lg"
          }
          showCloseButton={!busy}
          finalFocus={() => (returnFocus.current?.isConnected ? returnFocus.current : undefined)}
        >
          {(action?.kind === "sign-in" || action?.kind === "use") && (
            <TermsStep
              key={`${action.harness}:${action.provider ?? ""}`}
              worker={worker}
              harness={action.harness}
              login={logins.data?.find(
                (entry) =>
                  entry.harness === action.harness &&
                  (action.provider
                    ? entry.provider === action.provider
                    : action.harness !== "oh_my_pi"),
              )}
              providers={[
                ...new Set([
                  ...(logins.data ?? [])
                    .filter((entry) => entry.harness === action.harness)
                    .map((entry) => entry.provider),
                  "anthropic",
                  "openai-codex",
                ]),
              ]}
              use={action.kind === "use"}
              onDone={async (login) => {
                if (login.harness === "oh_my_pi" && login.state === "signed_in" && !login.chosen)
                  await api.choose({
                    worker_id: worker.id,
                    harness: login.harness,
                    provider: login.provider,
                  });
                await api.refresh("worker-logins", worker.id);
                setAction(
                  login.state === "signed_in"
                    ? undefined
                    : {
                        kind: "terminal",
                        harness: login.harness,
                        provider: login.provider ?? undefined,
                      },
                );
              }}
            />
          )}
          {action?.kind === "terminal" && (
            <>
              <DialogHeader>
                <DialogTitle>
                  <Trans>Sign in to {harnessNames[action.harness]}</Trans>
                </DialogTitle>
                <DialogDescription>
                  <Trans>
                    Complete the provider's sign-in on {worker.name}. The login stays where{" "}
                    {harnessNames[action.harness]} always keeps it on that computer.
                  </Trans>
                </DialogDescription>
              </DialogHeader>
              <SignInTerminal
                workerId={worker.id}
                harness={action.harness}
                provider={action.provider}
              />
            </>
          )}
          {action?.kind === "stop" && (
            <>
              <DialogHeader>
                <DialogTitle>
                  <Trans>Stop using this login</Trans>
                </DialogTitle>
                <DialogDescription>
                  <Trans>
                    Gremlet stops using the {harnessNames[action.login.harness]} login on{" "}
                    {worker.name}. It stays signed in on that computer outside Gremlet.
                  </Trans>
                </DialogDescription>
              </DialogHeader>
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
                  onClick={async () => {
                    setBusy(true);
                    setError("");
                    try {
                      const result = await api.signOut({
                        worker_id: worker.id,
                        harness: action.login.harness,
                        provider: action.login.provider,
                      });
                      setStopped(result.left_on_worker);
                      setAction(undefined);
                    } catch {
                      setError(t`Could not stop using this login. Try again.`);
                    } finally {
                      setBusy(false);
                      void api.refresh("worker-logins", worker.id);
                    }
                  }}
                >
                  <Trans>Stop using</Trans>
                </Button>
              </DialogFooter>
            </>
          )}
        </DialogContent>
      </Dialog>
    </section>
  );
}

function TermsStep({
  worker,
  harness,
  login,
  providers,
  use,
  onDone,
}: {
  worker: Worker;
  harness: Harness;
  login?: WorkerLogin;
  providers: string[];
  use: boolean;
  onDone: (login: WorkerLogin) => Promise<void>;
}) {
  const { t } = useLingui();
  const api = useLoginActions();
  const confirmationId = useId();
  const [provider, setProvider] = useState(
    login?.provider ?? (harness === "oh_my_pi" ? "" : undefined),
  );
  const [notice, setNotice] = useState<Notice | undefined>(login?.notice ?? undefined);
  const [read, setRead] = useState(false);
  const [confirmation, setConfirmation] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const risk = notice?.kind === "risk";
  const confirmed = read && (!risk || confirmation === notice?.confirmation);
  const name = harnessNames[harness];

  async function run(step: () => Promise<void>, failure: string) {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await step();
    } catch {
      setError(failure);
    } finally {
      setBusy(false);
    }
  }

  if (!notice) {
    return (
      <form
        className="grid gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          void run(async () => {
            setNotice(await api.notice({ worker_id: worker.id, harness, provider }));
          }, t`Could not load the provider's notice. Try again.`);
        }}
      >
        <DialogHeader>
          <DialogTitle>
            <Trans>Sign in to {name}</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>Read the provider's notice before {worker.name} uses a login.</Trans>
          </DialogDescription>
        </DialogHeader>
        {harness === "oh_my_pi" && (
          <label className="grid gap-1.5">
            <span>
              <Trans>Provider</Trans>
            </span>
            <select
              className={fieldClass}
              value={provider}
              disabled={busy}
              required
              onChange={(event) => setProvider(event.currentTarget.value)}
            >
              <option value="" disabled>
                {t`Choose a provider`}
              </option>
              {providers.map((entry) => (
                <option key={entry} value={entry}>
                  {entry}
                </option>
              ))}
            </select>
          </label>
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
          <Button type="submit" disabled={busy || provider === ""}>
            <Trans>Read the notice</Trans>
          </Button>
        </DialogFooter>
      </form>
    );
  }

  return (
    <form
      className="grid gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        if (!confirmed) return;
        void run(async () => {
          const acknowledged = await api.acknowledge({
            worker_id: worker.id,
            harness,
            provider,
            notice_version: notice.version,
            confirmation: risk ? confirmation : undefined,
          });
          await onDone(acknowledged);
        }, t`Could not acknowledge the notice. Check whether it has changed and try again.`);
      }}
    >
      <DialogHeader>
        <DialogTitle>{risk ? t`Provider risk warning` : t`Provider terms`}</DialogTitle>
        <DialogDescription className="wrap-anywhere">
          {t`${name} on ${worker.name} · Notice version ${notice.version}`}
        </DialogDescription>
      </DialogHeader>
      <p className="rounded-lg border bg-muted/30 p-3 text-sm whitespace-pre-wrap wrap-anywhere">
        {notice.text}
      </p>
      <p className="text-sm text-muted-foreground">
        <Trans>
          Gremlet never sees, stores, or moves this login. It lives where {name} always keeps it on
          this computer, and it also works outside Gremlet.
        </Trans>
      </p>
      <label className="flex items-start gap-2">
        <input
          type="checkbox"
          className="mt-0.5 accent-primary"
          checked={read}
          disabled={busy}
          onChange={(event) => setRead(event.currentTarget.checked)}
        />
        <span>
          <Trans>I have read the provider's terms.</Trans>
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
          <span id={`${confirmationId}-hint`} className="text-xs text-muted-foreground">
            {t`Type ${notice.confirmation ?? provider} exactly to accept the risk.`}
          </span>
        </div>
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
        <Button type="submit" disabled={busy || !confirmed}>
          {use ? t`Use this login` : t`Continue to sign-in`}
        </Button>
      </DialogFooter>
    </form>
  );
}
