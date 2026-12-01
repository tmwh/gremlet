import type { components } from "@gremlet/api-client";
import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@gremlet/ui/components/dialog";
import { Input } from "@gremlet/ui/components/input";
import { Label } from "@gremlet/ui/components/label";
import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { Plus } from "lucide-react";
import { type FormEvent, type ReactNode, useEffect, useId, useRef, useState } from "react";
import { result, useCompany } from "../company/queries";
import { useWorkers } from "../company/workspace/queries";
import { hostBridge } from "../host-bridge";
import { sentence } from "../issue-view/terminal-access";

export const WORKER_ENROLLMENT_LABEL = "gremlet.enrollment";
const pollMs = 2000;
const tokenFile = "gremlet-enrollment-token";

export function AddWorkerDialog() {
  const { scope, role } = useCompany();
  const canEnroll = role === "owner" || role === "admin";
  const desktop = hostBridge.isDesktop();
  if (!scope) return null;
  return (
    <WorkerDialog
      key={JSON.stringify([scope, canEnroll])}
      origin={scope[1]}
      canEnroll={canEnroll}
      desktop={desktop}
    />
  );
}

function WorkerDialog({
  origin,
  canEnroll,
  desktop,
}: {
  origin: string;
  canEnroll: boolean;
  desktop: boolean;
}) {
  const { t } = useLingui();
  const [open, setOpen] = useState(false);
  const [way, setWay] = useState<"pair" | "token">("pair");
  const choices = [
    {
      value: "pair",
      title: t`This computer`,
      detail: t`Your personal worker. Your teams run on it, as your user.`,
    },
    {
      value: "token",
      title: t`A shared Linux server`,
      detail: t`Every team can run on it, each attempt in a container.`,
    },
  ] as const;
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (next) setWay("pair");
      }}
    >
      <DialogTrigger render={<Button />}>
        <Plus aria-hidden />
        <Trans>Add worker</Trans>
      </DialogTrigger>
      <DialogContent
        showCloseButton={false}
        className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-lg"
      >
        <DialogHeader>
          <DialogTitle>
            <Trans>Add worker</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>Connect a machine that can run agents for your organization.</Trans>
          </DialogDescription>
        </DialogHeader>
        {open && canEnroll ? (
          <fieldset className="grid min-w-0 gap-2 min-[480px]:grid-cols-2">
            <legend className="sr-only">
              <Trans>What to add</Trans>
            </legend>
            {choices.map((choice) => (
              <label
                key={choice.value}
                className="grid cursor-pointer gap-0.5 rounded-lg border p-3 has-checked:border-primary has-checked:bg-accent/40 has-focus-visible:ring-2 has-focus-visible:ring-ring"
              >
                <span className="flex items-center gap-2 font-medium">
                  <input
                    type="radio"
                    name="add-worker-way"
                    value={choice.value}
                    checked={way === choice.value}
                    onChange={() => setWay(choice.value)}
                    className="accent-primary"
                  />
                  {choice.title}
                </span>
                <span className="text-xs text-muted-foreground">{choice.detail}</span>
              </label>
            ))}
          </fieldset>
        ) : null}
        {open && way === "token" && canEnroll ? <ServerEnrollment origin={origin} /> : null}
        {open && (way === "pair" || !canEnroll) ? (
          desktop ? (
            <>
              <p className="text-sm text-muted-foreground">
                <Trans>The desktop app pairs this computer for you.</Trans>
              </p>
              <DialogFooter>
                <DialogClose render={<Button variant="outline" />}>
                  <Trans>Close</Trans>
                </DialogClose>
                <Button nativeButton={false} render={<Link to="/this-computer" />}>
                  <Trans>Pair this computer</Trans>
                </Button>
              </DialogFooter>
            </>
          ) : (
            <PairComputer origin={origin} inDialog />
          )
        ) : null}
      </DialogContent>
    </Dialog>
  );
}

type Enrollment = { id: string; marker: string; expiresAt: number };

function ServerEnrollment({ origin }: { origin: string }) {
  const { t } = useLingui();
  const company = useCompany();
  const cache = useQueryClient();
  const fieldId = useId();
  const secret = useRef<string | null>(null);
  const lifetime = useRef<AbortController | null>(null);
  const busy = useRef(false);
  const [pending, setPending] = useState(false);
  const [enrollment, setEnrollment] = useState<Enrollment>();
  const [expired, setExpired] = useState(false);
  const [revocation, setRevocation] = useState<{ used: boolean }>();
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState("");
  const { data: workers, refetch: refreshWorkers, isError: workerReadFailed } = useWorkers();
  const worker = enrollment
    ? workers?.find(({ labels }) => labels[WORKER_ENROLLMENT_LABEL] === enrollment.marker)
    : undefined;
  const statusKey = company.key("enrollment-tokens", enrollment?.id);
  const tokenStatus = useQuery({
    queryKey: statusKey,
    enabled: Boolean(enrollment && !worker && !revocation),
    refetchInterval: pollMs,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      let cursor: string | undefined;
      do {
        const page = result(
          await client.GET("/v1/enrollment-tokens", {
            params: { header, query: { cursor } },
            cache: "no-store",
            signal,
          }),
        );
        const entry = page.items.find(({ id }) => id === enrollment?.id);
        if (entry)
          return { used: entry.uses >= entry.max_uses, revoked: Boolean(entry.revoked_at) };
        cursor = page.next_cursor ?? undefined;
      } while (cursor);
      return null;
    },
  });
  const used = revocation?.used ?? tokenStatus.data?.used === true;
  const revokedToken = Boolean(revocation || tokenStatus.data?.revoked);
  const canCopy = enrollment && !worker && !used && !revokedToken && !expired;
  const starting = !enrollment || (!used && (revokedToken || expired));

  useEffect(() => {
    const controller = new AbortController();
    lifetime.current = controller;
    return () => {
      controller.abort();
      secret.current = null;
    };
  }, []);

  useEffect(() => {
    if (!enrollment) return;
    const timer = window.setTimeout(
      () => setExpired(true),
      Math.max(0, enrollment.expiresAt - Date.now()),
    );
    return () => window.clearTimeout(timer);
  }, [enrollment]);

  useEffect(() => {
    if (!enrollment || worker || (revokedToken && !used)) return;
    void refreshWorkers();
    const timer = window.setInterval(() => void refreshWorkers({ cancelRefetch: false }), pollMs);
    return () => window.clearInterval(timer);
  }, [enrollment, refreshWorkers, revokedToken, used, worker]);

  useEffect(() => {
    if (!canCopy) secret.current = null;
  }, [canCopy]);

  async function createToken(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const signal = lifetime.current?.signal;
    if (!starting || worker || !signal || signal.aborted || busy.current) return;
    const pool = String(new FormData(event.currentTarget).get("pool") ?? "").trim();
    busy.current = true;
    setPending(true);
    setError("");
    try {
      const marker = crypto.randomUUID();
      const { client, header } = company.request();
      const { token, enrollment_token: entry } = result(
        await client.POST("/v1/enrollment-tokens", {
          params: { header },
          body: {
            description: "Add worker",
            labels: { [WORKER_ENROLLMENT_LABEL]: marker },
            pool: pool || null,
            max_uses: 1,
            expires_in_minutes: 10,
          },
          cache: "no-store",
          signal,
        }),
      );
      if (signal.aborted) return;
      const expiresAt = Date.parse(entry.expires_at);
      if (!Number.isFinite(expiresAt)) throw new Error();
      secret.current = token;
      setEnrollment({ id: entry.id, marker, expiresAt });
      setCopied(false);
      setExpired(Date.now() >= expiresAt);
      setRevocation(undefined);
    } catch {
      if (!signal.aborted) setError(t`Could not create an enrollment token. Try again.`);
    } finally {
      busy.current = false;
      if (!signal.aborted) setPending(false);
    }
  }

  async function copyToken() {
    const signal = lifetime.current?.signal;
    if (
      !canCopy ||
      !secret.current ||
      !signal ||
      signal.aborted ||
      Date.now() >= enrollment.expiresAt
    )
      return;
    setError("");
    try {
      await navigator.clipboard.writeText(secret.current);
      if (!signal.aborted) setCopied(true);
    } catch {
      if (!signal.aborted) setError(t`Could not copy the token. Check clipboard permissions.`);
    }
  }

  async function revokeToken() {
    const signal = lifetime.current?.signal;
    if (!enrollment || !signal || signal.aborted || busy.current) return;
    busy.current = true;
    setPending(true);
    setError("");
    try {
      const { client, header } = company.request();
      const entry = result(
        await client.POST("/v1/enrollment-tokens/revoke", {
          params: { header },
          body: { id: enrollment.id },
          cache: "no-store",
          signal,
        }),
      );
      if (signal.aborted) return;
      secret.current = null;
      setRevocation({ used: entry.uses >= entry.max_uses });
      void cache.cancelQueries({ queryKey: statusKey, exact: true });
    } catch {
      if (!signal.aborted) setError(t`Could not revoke the token. Try again.`);
    } finally {
      busy.current = false;
      if (!signal.aborted) setPending(false);
    }
  }

  const command = `gremlet worker enroll --server '${origin.replaceAll("'", "'\"'\"'")}' --token-file ./${tokenFile}`;
  return (
    <form onSubmit={createToken} className="min-w-0 space-y-4" aria-busy={pending}>
      {worker ? (
        <div role="status" className="space-y-2">
          <h3 className="font-medium">
            <Trans>Worker added</Trans>
          </h3>
          <p className="break-all">{worker.hostname}</p>
          <p className="text-muted-foreground">
            {worker.status === "online" ? (
              <Trans>Online</Trans>
            ) : (
              <Trans>
                Registered. Start the worker with <code>gremlet worker run</code>.
              </Trans>
            )}
          </p>
        </div>
      ) : starting ? (
        <>
          <div className="space-y-2">
            <p data-shared-note>
              <Trans>
                A token adds a shared worker: every team in the organization can run on it, and it
                runs each attempt in a container. That needs Linux with Docker. For your own Mac or
                Windows computer, choose This computer: a token would add a worker that never runs
                anything there.
              </Trans>
            </p>
            {enrollment ? (
              <p role="status" className="text-muted-foreground">
                {revokedToken ? t`The token was revoked.` : t`The token expired.`}
              </p>
            ) : null}
            <p className="text-muted-foreground">
              <Trans>
                Create a token for a machine you trust. It can enroll one worker for your
                organization and expires after 10 minutes.
              </Trans>
            </p>
            <Label htmlFor={fieldId}>
              <Trans>Worker pool (optional)</Trans>
            </Label>
            <Input id={fieldId} name="pool" maxLength={100} disabled={pending} />
          </div>
        </>
      ) : (
        <div className="space-y-3">
          {canCopy ? (
            <>
              <p>
                <Trans>
                  With the Gremlet CLI installed on the other machine, save the token in a private
                  file named <code>{tokenFile}</code> with mode 600. Use a text editor, not your
                  shell.
                </Trans>
              </p>
              <Button type="button" variant="outline" disabled={pending} onClick={copyToken}>
                <Trans>Copy token</Trans>
              </Button>
              {copied ? (
                <p role="status" className="text-muted-foreground">
                  <Trans>Token copied.</Trans>
                </p>
              ) : null}
              <p>
                <Trans>Run this in the directory containing the token file:</Trans>
              </p>
              <pre className="rounded-md border bg-muted/40 p-3 text-xs break-all whitespace-pre-wrap">
                <code>{command}</code>
              </pre>
              <p className="text-muted-foreground">
                <Trans>
                  Delete the token file after enrolling, then run <code>gremlet worker run</code>.
                  You cannot copy the token again after you close this dialog.
                </Trans>
              </p>
            </>
          ) : null}
          <p role="status">
            {used ? t`Token used. Waiting for the worker to appear…` : t`Waiting for the worker…`}
          </p>
          {workerReadFailed || tokenStatus.isError ? (
            <p className="text-muted-foreground">
              <Trans>Could not check enrollment. Retrying…</Trans>
            </p>
          ) : null}
        </div>
      )}
      {error ? (
        <p role="alert" className="text-destructive">
          {error}
        </p>
      ) : null}
      <DialogFooter>
        <DialogClose render={<Button variant="outline" />}>
          {worker ? t`Done` : t`Close`}
        </DialogClose>
        {!worker && starting ? (
          <Button type="submit" disabled={pending}>
            {pending ? t`Creating token…` : t`Create enrollment token`}
          </Button>
        ) : null}
        {canCopy ? (
          <Button type="button" variant="destructive" disabled={pending} onClick={revokeToken}>
            {pending ? t`Revoking token…` : t`Revoke token`}
          </Button>
        ) : null}
      </DialogFooter>
    </form>
  );
}

type Paired = components["schemas"]["Worker"];
type Preview = { code: string; pairing: components["schemas"]["PendingWorkerPairing"] };

export function PairComputer({
  origin,
  initialCode = "",
  inDialog = false,
}: {
  origin: string;
  initialCode?: string;
  inDialog?: boolean;
}) {
  const { t, i18n } = useLingui();
  const company = useCompany();
  const cache = useQueryClient();
  const codeId = useId();
  const nameId = useId();
  const [code, setCode] = useState(initialCode);
  const [name, setName] = useState("");
  const [settingUp, setSettingUp] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [paired, setPaired] = useState<Paired>();
  const [preview, setPreview] = useState<Preview>();
  const [removed, setRemoved] = useState(false);
  const { data: workers } = useWorkers(paired && !removed ? pollMs : undefined);
  const current = paired && workers?.find(({ id }) => id === paired.id);
  const command = `gremlet worker pair --server '${origin.replaceAll("'", "'\"'\"'")}'`;

  async function lookUp(value: string) {
    if (pending || !value.trim()) return;
    setPending(true);
    setError("");
    try {
      const { client, header } = company.request();
      const { data, error: problem } = await client.POST("/v1/worker-pairings/lookup", {
        params: { header },
        body: { code: value.trim() },
        cache: "no-store",
      });
      if (!data) {
        setError(
          problem?.detail
            ? sentence(problem.detail)
            : problem?.status === 404
              ? t`No computer is waiting with this code. It may have expired or been used: run gremlet worker pair again for a new one.`
              : t`Could not look up the code. Check it and try again.`,
        );
        return;
      }
      setPreview({ code: value.trim(), pairing: data });
      setName(data.hostname);
      setSettingUp(false);
    } catch {
      setError(t`Could not look up the code. Check it and try again.`);
    } finally {
      setPending(false);
    }
  }

  const lookedUp = useRef(false);
  useEffect(() => {
    if (lookedUp.current || !initialCode.trim()) return;
    lookedUp.current = true;
    void lookUp(initialCode);
  });

  async function confirm(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (pending || !preview || !settingUp || !name.trim()) return;
    setPending(true);
    setError("");
    try {
      const { client, header } = company.request();
      const { data, error: problem } = await client.POST("/v1/worker-pairings/confirm", {
        params: { header },
        body: { code: preview.code, name: name.trim() },
        cache: "no-store",
      });
      if (!data) {
        setError(
          problem?.detail
            ? sentence(problem.detail)
            : t`Could not confirm the code. Check it and try again.`,
        );
        return;
      }
      setPaired(data);
      void cache.invalidateQueries({ queryKey: company.key("workers") });
    } catch {
      setError(t`Could not confirm the code. Check it and try again.`);
    } finally {
      setPending(false);
    }
  }

  async function remove() {
    if (!paired || pending) return;
    setPending(true);
    setError("");
    try {
      const { client, header } = company.request();
      result(
        await client.POST("/v1/workers/remove", { params: { header }, body: { id: paired.id } }),
      );
      setRemoved(true);
      void cache.invalidateQueries({ queryKey: company.key("workers") });
    } catch {
      setError(t`Could not remove the worker. Try again.`);
    } finally {
      setPending(false);
    }
  }

  const close = inDialog ? (
    <DialogClose render={<Button variant="outline" />}>{paired ? t`Done` : t`Close`}</DialogClose>
  ) : (
    <Button variant="outline" nativeButton={false} render={<Link to="/workers" />}>
      <Trans>Back to workers</Trans>
    </Button>
  );

  if (paired) {
    return (
      <div className="min-w-0 space-y-3" data-paired={removed ? "removed" : "paired"}>
        {removed ? (
          <p role="status">
            <Trans>{paired.name} was removed. Nothing runs on it.</Trans>
          </p>
        ) : (
          <>
            <div role="status" className="space-y-1">
              <h3 className="font-medium">
                <Trans>Paired as your personal worker</Trans>
              </h3>
              <p className="break-all" data-worker-name>
                {paired.name}
              </p>
              {paired.name !== paired.hostname && (
                <p className="break-all text-muted-foreground" data-hostname>
                  {paired.hostname}
                </p>
              )}
              <p className="text-muted-foreground">
                {current?.status === "online" ? (
                  <Trans>Online</Trans>
                ) : (
                  <Trans>
                    Start it on that computer with <code>gremlet worker run</code>.
                  </Trans>
                )}
              </p>
            </div>
            <p>
              <Trans>
                Check that the terminal printed this key fingerprint. If it did not, the code came
                from another machine: remove it now.
              </Trans>
            </p>
            <pre className="rounded-md border bg-muted/40 p-3 text-xs break-all whitespace-pre-wrap">
              <code data-key-fingerprint>{paired.key_fingerprint}</code>
            </pre>
          </>
        )}
        {error ? (
          <p role="alert" className="text-destructive">
            {error}
          </p>
        ) : null}
        <DialogFooterOrRow inDialog={inDialog}>
          {close}
          {!removed ? (
            <Button
              type="button"
              variant="destructive"
              disabled={pending}
              onClick={() => void remove()}
            >
              <Trans>Remove this worker</Trans>
            </Button>
          ) : null}
        </DialogFooterOrRow>
      </div>
    );
  }

  if (preview) {
    const { pairing } = preview;
    return (
      <form onSubmit={confirm} className="min-w-0 space-y-3" aria-busy={pending} data-preview>
        <div className="space-y-1">
          <h3 className="font-medium">
            <Trans>Is this your computer?</Trans>
          </h3>
          <p>
            <Trans>
              The code {preview.code} belongs to{" "}
              <strong className="break-all" data-hostname>
                {pairing.hostname}
              </strong>{" "}
              ({pairing.os} · {pairing.arch}).
            </Trans>
          </p>
        </div>
        <p>
          <Trans>
            Check that its terminal printed this key fingerprint beside the code. If it did not, the
            code came from another machine: do not confirm it.
          </Trans>
        </p>
        <pre className="rounded-md border bg-muted/40 p-3 text-xs break-all whitespace-pre-wrap">
          <code data-key-fingerprint>{pairing.key_fingerprint}</code>
        </pre>
        <div className="space-y-1.5">
          <Label htmlFor={nameId}>
            <Trans>Worker name</Trans>
          </Label>
          <Input
            id={nameId}
            name="name"
            value={name}
            onChange={(event) => setName(event.target.value)}
            maxLength={100}
            autoComplete="off"
            disabled={pending}
            required
          />
        </div>
        <label className="flex items-start gap-2">
          <input
            type="checkbox"
            name="setting-up"
            className="mt-0.5 accent-primary"
            checked={settingUp}
            disabled={pending}
            onChange={(event) => setSettingUp(event.currentTarget.checked)}
          />
          <span>
            <Trans>I am setting this computer up right now.</Trans>
          </span>
        </label>
        <p className="text-muted-foreground">
          <Trans>
            Confirming makes it your personal worker. The code expires at{" "}
            {i18n.date(new Date(pairing.expires_at), { timeStyle: "short" })}.
          </Trans>
        </p>
        {error ? (
          <p role="alert" className="text-destructive">
            {error}
          </p>
        ) : null}
        <DialogFooterOrRow inDialog={inDialog}>
          <Button
            type="button"
            variant="outline"
            disabled={pending}
            onClick={() => {
              setPreview(undefined);
              setError("");
            }}
          >
            <Trans>Use another code</Trans>
          </Button>
          <Button type="submit" disabled={pending || !settingUp || !name.trim()}>
            {pending ? t`Confirming…` : t`Confirm pairing`}
          </Button>
        </DialogFooterOrRow>
      </form>
    );
  }

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        void lookUp(code);
      }}
      className="min-w-0 space-y-3"
      aria-busy={pending}
    >
      <p className="text-muted-foreground">
        <Trans>
          The computer becomes your personal worker. Only your teams run there, as your user, and
          their agents are not confined to their workspaces.
        </Trans>
      </p>
      <p>
        <Trans>With the Gremlet CLI installed, run this in a terminal on that computer:</Trans>
      </p>
      <pre className="rounded-md border bg-muted/40 p-3 text-xs break-all whitespace-pre-wrap">
        <code>{command}</code>
      </pre>
      <p>
        <Trans>It prints a code and a link. Open the link, or enter the code here.</Trans>
      </p>
      <div className="space-y-1.5">
        <Label htmlFor={codeId}>
          <Trans>Pairing code</Trans>
        </Label>
        <Input
          id={codeId}
          name="code"
          value={code}
          onChange={(event) => setCode(event.target.value)}
          placeholder="K7Q4-MXAB"
          autoComplete="off"
          autoCapitalize="characters"
          spellCheck={false}
          disabled={pending}
          required
        />
      </div>
      {error ? (
        <p role="alert" className="text-destructive">
          {error}
        </p>
      ) : null}
      <DialogFooterOrRow inDialog={inDialog}>
        {close}
        <Button type="submit" disabled={pending || !code.trim()}>
          {pending ? t`Looking up…` : t`Look up the computer`}
        </Button>
      </DialogFooterOrRow>
    </form>
  );
}

function DialogFooterOrRow({ inDialog, children }: { inDialog: boolean; children: ReactNode }) {
  return inDialog ? (
    <DialogFooter>{children}</DialogFooter>
  ) : (
    <div className="flex flex-wrap justify-end gap-2">{children}</div>
  );
}
