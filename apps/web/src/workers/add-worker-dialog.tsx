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
import { type FormEvent, useEffect, useId, useRef, useState } from "react";
import { result, useCompany } from "../company/queries";
import { useWorkers } from "../company/workspace/queries";
import { hostBridge } from "../host-bridge";

export const WORKER_ENROLLMENT_LABEL = "gremlet.enrollment";
const pollMs = 2000;
const tokenFile = "gremlet-enrollment-token";

export function AddWorkerDialog() {
  const { scope, role } = useCompany();
  const canEnroll = role === "owner" || role === "admin";
  const desktop = hostBridge.isDesktop();
  if (!scope || (!canEnroll && !desktop)) return null;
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
  const [open, setOpen] = useState(false);
  return (
    <Dialog open={open} onOpenChange={setOpen}>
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
        {open && canEnroll ? <ServerEnrollment origin={origin} desktop={desktop} /> : null}
        {open && !canEnroll ? (
          <DialogFooter>
            <DialogClose render={<Button variant="outline" />}>
              <Trans>Close</Trans>
            </DialogClose>
            <Button nativeButton={false} render={<Link to="/this-computer" />}>
              <Trans>This computer</Trans>
            </Button>
          </DialogFooter>
        ) : null}
      </DialogContent>
    </Dialog>
  );
}

type Enrollment = { id: string; marker: string; expiresAt: number };

function ServerEnrollment({ origin, desktop }: { origin: string; desktop: boolean }) {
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
          {desktop ? (
            <Button variant="outline" nativeButton={false} render={<Link to="/this-computer" />}>
              <Trans>This computer</Trans>
            </Button>
          ) : null}
          <div className="space-y-2">
            <h3 className="font-medium">
              <Trans>Another machine</Trans>
            </h3>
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
