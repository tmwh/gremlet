import { Button } from "@gremlet/ui/components/button";
import { Input } from "@gremlet/ui/components/input";
import { Label } from "@gremlet/ui/components/label";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useEffect, useRef, useState } from "react";
import { AuthPage, AuthStatus } from "../auth-page";
import { getInstanceUrl } from "../instance-config";
import { SignInForm } from "../sign-in-form";
import { useWebAuth } from "../web-auth";
import {
  approveDevice,
  DeviceError,
  type DeviceRequest,
  denyDevice,
  lookupDevice,
} from "./device-api";
import { OrganizationChoice, ScopeChoice } from "./grant-parts";

const phoneButton = "max-[760px]:min-h-11";
const preTicked = ["read", "issues"];

type View =
  | { kind: "code" }
  | { kind: "checking"; code: string; organizationName: string }
  | { kind: "missing" }
  | { kind: "limited" }
  | { kind: "gone" }
  | { kind: "failed"; code: string; organizationId: string }
  | {
      kind: "review";
      code: string;
      request: DeviceRequest;
      ticked: string[];
      notice?: string;
    }
  | { kind: "decided"; decision: "approved" | "denied"; organizationName: string };

/** Only reading and issue work start ticked: the code may come from someone else's terminal, so anything more takes a tick. */
const startTicked = (request: DeviceRequest) =>
  request.scopes
    .filter((scope) => scope.requested && scope.allowed_by_role && preTicked.includes(scope.name))
    .map((scope) => scope.name);

/** /device: the CLI's code, then who asked and what it may do, then the answer. */
export function DevicePage({ code: linked }: { code?: string }) {
  const auth = useWebAuth();
  const instance = getInstanceUrl();
  const { t } = useLingui();
  if (!auth || !instance) {
    return (
      <AuthPage
        title={<Trans>Sign in the Gremlet CLI</Trans>}
        description={<Trans>Open this page in a browser, where you are signed in.</Trans>}
      />
    );
  }
  if (auth.state.kind === "loading" || auth.state.kind === "error") {
    return <AuthStatus offline={auth.state.kind === "error"} retry={auth.retry} />;
  }
  if (auth.state.kind === "setup") {
    return (
      <AuthPage
        title={<Trans>Sign in the Gremlet CLI</Trans>}
        description={t`This instance is not set up yet.`}
      />
    );
  }
  if (auth.state.kind === "signed-out") {
    return (
      <AuthPage
        title={<Trans>Sign in the Gremlet CLI</Trans>}
        description={<Trans>Sign in here first. Then this page asks about the CLI's code.</Trans>}
      >
        <SignInForm />
      </AuthPage>
    );
  }
  return (
    <DeviceAnswer
      origin={instance.origin}
      organizations={auth.state.info.organizations}
      linked={linked}
    />
  );
}

export function DeviceAnswer({
  origin,
  organizations,
  linked,
}: {
  origin: string;
  organizations: { id: string; name: string; role: string }[];
  linked?: string;
}) {
  const { i18n, t } = useLingui();
  const [view, setView] = useState<View>({ kind: "code" });
  const [typed, setTyped] = useState(linked ?? "");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string>();
  const turn = useRef(0);
  const first = organizations[0];
  const nameOf = (id: string) => organizations.find((entry) => entry.id === id)?.name ?? "";

  async function read(code: string, organizationId: string, notice?: string, keep?: View) {
    const mine = ++turn.current;
    setProblem(undefined);
    setView({ kind: "checking", code, organizationName: nameOf(organizationId) });
    try {
      const request = await lookupDevice(origin, organizationId, code);
      if (mine !== turn.current) return;
      setView({ kind: "review", code, request, ticked: startTicked(request), notice });
    } catch (error) {
      if (mine !== turn.current) return;
      const status = error instanceof DeviceError ? error.status : 0;
      if (keep?.kind === "review") {
        setView(keep);
        setProblem(
          t`Could not check the code in ${nameOf(organizationId)}, so this is still for ${keep.request.organization.name}. Choose it again to try once more.`,
        );
        return;
      }
      if (status === 404) setView({ kind: "missing" });
      else if (status === 429) setView({ kind: "limited" });
      else setView({ kind: "failed", code, organizationId });
    }
  }

  const reading = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the linked code is read once, when the page opens
  useEffect(() => {
    if (!linked || !first || reading.current) return;
    reading.current = true;
    void read(linked, first.id);
  }, []);

  const expires = view.kind === "review" ? view.request.expires_at : undefined;
  useEffect(() => {
    if (!expires) return;
    const wait = Date.parse(expires) - Date.now();
    const timer = setTimeout(() => setView({ kind: "missing" }), Math.max(0, wait));
    return () => clearTimeout(timer);
  }, [expires]);

  async function decide(review: Extract<View, { kind: "review" }>, approve: boolean) {
    if (busy) return;
    setBusy(true);
    setProblem(undefined);
    try {
      const { request, code, ticked } = review;
      if (approve) {
        const granted = request.scopes
          .filter((scope) => scope.requested && ticked.includes(scope.name))
          .map((scope) => scope.name);
        await approveDevice(origin, request, code, granted);
      } else {
        await denyDevice(origin, request.organization.id, code);
      }
      turn.current++;
      setView({
        kind: "decided",
        decision: approve ? "approved" : "denied",
        organizationName: request.organization.name,
      });
    } catch (error) {
      const status = error instanceof DeviceError ? error.status : 0;
      if (status === 404) setView({ kind: "missing" });
      else if (status === 429) setView({ kind: "limited" });
      else if (status === 409) setView({ kind: "gone" });
      else
        setProblem(
          approve ? t`Could not approve it. Try again.` : t`Could not deny it. Try again.`,
        );
    } finally {
      setBusy(false);
    }
  }

  const title = <Trans>Sign in the Gremlet CLI</Trans>;
  const again = (
    <Button
      type="button"
      variant="outline"
      className={phoneButton}
      onClick={() => {
        setTyped("");
        setView({ kind: "code" });
      }}
    >
      <Trans>Enter another code</Trans>
    </Button>
  );

  if (!first) {
    return (
      <AuthPage
        title={title}
        description={<Trans>You are not a member of an organization here.</Trans>}
      />
    );
  }
  if (view.kind === "code") {
    return (
      <AuthPage title={title} description={<Trans>Type the code your terminal shows.</Trans>}>
        <form
          className="space-y-4"
          onSubmit={(event) => {
            event.preventDefault();
            if (typed.trim()) void read(typed.trim(), first.id);
          }}
        >
          <div className="space-y-2">
            <Label htmlFor="device-code">
              <Trans>Code from your terminal</Trans>
            </Label>
            <Input
              id="device-code"
              value={typed}
              onChange={(event) => setTyped(event.target.value)}
              autoComplete="off"
              autoCapitalize="characters"
              spellCheck={false}
              maxLength={32}
              className="font-mono"
              required
            />
          </div>
          <Button type="submit" className={`w-full ${phoneButton}`}>
            <Trans>Continue</Trans>
          </Button>
        </form>
      </AuthPage>
    );
  }
  if (view.kind === "checking") {
    return (
      <AuthPage title={title}>
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Checking the code in {view.organizationName}…</Trans>
        </p>
      </AuthPage>
    );
  }
  if (
    view.kind === "missing" ||
    view.kind === "gone" ||
    view.kind === "limited" ||
    view.kind === "failed"
  ) {
    return (
      <AuthPage title={title}>
        <div className="space-y-4 text-sm" data-device-state={view.kind}>
          <p role="alert">
            {view.kind === "missing" ? (
              <Trans>
                No sign-in is waiting with this code. Check it in your terminal, or run the command
                again for a new one. A code lasts 10 minutes and works once.
              </Trans>
            ) : view.kind === "gone" ? (
              <Trans>
                This sign-in was decided or expired in the meantime. Nothing was signed in. Run the
                command again in your terminal for a new code.
              </Trans>
            ) : view.kind === "limited" ? (
              <Trans>Too many wrong codes. Wait 10 minutes and try again.</Trans>
            ) : (
              <Trans>Could not check the code. Nothing was signed in.</Trans>
            )}
          </p>
          {view.kind === "failed" ? (
            <Button
              type="button"
              variant="outline"
              className={phoneButton}
              onClick={() => void read(view.code, view.organizationId)}
            >
              <Trans>Try again</Trans>
            </Button>
          ) : view.kind === "missing" || view.kind === "gone" ? (
            again
          ) : null}
        </div>
      </AuthPage>
    );
  }
  if (view.kind === "decided") {
    return (
      <AuthPage
        title={view.decision === "approved" ? <Trans>Signed in</Trans> : <Trans>Denied</Trans>}
      >
        <p role="status" className="text-sm" data-device-state={view.decision}>
          {view.decision === "approved" ? (
            <Trans>
              The Gremlet CLI now acts as you in {view.organizationName}. Go back to your terminal.
              You can close this page.
            </Trans>
          ) : (
            <Trans>Nothing was signed in. You can close this page.</Trans>
          )}
        </p>
      </AuthPage>
    );
  }

  const { request, ticked } = view;
  const minutes = Math.max(0, Math.floor((Date.now() - Date.parse(request.requested_at)) / 60_000));
  const asked = request.scopes.filter((scope) => scope.requested);
  const grantedElevated = asked.filter((scope) => scope.elevated && ticked.includes(scope.name));
  const switching = view;
  return (
    <AuthPage title={title}>
      <div className="space-y-5 text-sm" data-device-state="review">
        <p
          className="rounded-lg border border-destructive/40 bg-destructive/10 p-3"
          data-device-origin
        >
          {minutes < 1 ? (
            <Trans>
              Started just now, at{" "}
              {i18n.date(new Date(request.requested_at), { timeStyle: "short" })}, from{" "}
              {request.requested_from}.
            </Trans>
          ) : (
            <Trans>
              Started <Plural value={minutes} one="# minute" other="# minutes" /> ago, at{" "}
              {i18n.date(new Date(request.requested_at), { timeStyle: "short" })}, from{" "}
              {request.requested_from}.
            </Trans>
          )}{" "}
          <Trans>
            Approve only a sign-in you started yourself, just now, on a machine in front of you.
            Anyone can start one and send you a link with its code, and approving that signs them in
            as you.
          </Trans>
        </p>
        {switching.notice && <p role="status">{switching.notice}</p>}
        <dl className="grid gap-2">
          <div>
            <dt className="font-medium">
              <Trans>Code</Trans>
            </dt>
            <dd>
              <code className="wrap-anywhere text-base" data-device-code>
                {view.code.toUpperCase()}
              </code>
              <span className="block text-muted-foreground">
                <Trans>
                  Your terminal must show this code. It works until{" "}
                  {i18n.date(new Date(request.expires_at), { timeStyle: "short" })}.
                </Trans>
              </span>
            </dd>
          </div>
          <div>
            <dt className="font-medium">
              <Trans>App</Trans>
            </dt>
            <dd>
              {request.client.name}
              {request.client.host ? ` · ${request.client.host}` : ""}
            </dd>
          </div>
        </dl>
        <OrganizationChoice
          organizations={organizations}
          chosen={request.organization}
          disabled={busy}
          name="device-organization"
          problem={problem}
          onChoose={(id) => void read(view.code, id, undefined, view)}
          explanation={
            <Trans>
              The CLI will work in the one you choose and in no other. What it may do is listed for
              that one.
            </Trans>
          }
        />
        <ScopeChoice
          scopes={request.scopes}
          ticked={ticked}
          disabled={busy}
          asked={<Trans>What the CLI asked for. Only what is ticked is granted.</Trans>}
          elevatedNote={<Trans>Elevated: only for a terminal you would trust with this.</Trans>}
          nothingAllowed={
            <Trans>
              Your role in {request.organization.name} allows nothing of what the{" "}
              {request.client.name} asks for.
            </Trans>
          }
          onToggle={(name) =>
            setView({
              ...view,
              ticked: ticked.includes(name)
                ? ticked.filter((entry) => entry !== name)
                : [...ticked, name],
            })
          }
        />
        {grantedElevated.length > 0 && (
          <p
            className="rounded-lg border border-destructive/40 bg-destructive/10 p-3"
            data-elevated-ticked
          >
            <Trans>
              It will hold these elevated scopes, which change what teams may do or where they run:{" "}
              {grantedElevated.map((scope) => scope.name).join(", ")}. Anything that holds the
              sign-in can use them as you.
            </Trans>
          </p>
        )}
        <p className="text-muted-foreground">
          <Trans>
            The CLI will act as you in {request.organization.name}, within what is ticked and never
            beyond your role there, until you revoke it in Settings → Tokens. It signs in again
            after 90 days.
          </Trans>
        </p>
        {problem && organizations.length <= 1 && <p role="alert">{problem}</p>}
        <div className="flex flex-wrap justify-end gap-2">
          <Button
            type="button"
            variant="outline"
            className={phoneButton}
            disabled={busy}
            onClick={() => void decide(view, false)}
          >
            <Trans>Deny</Trans>
          </Button>
          <Button
            type="button"
            className={phoneButton}
            disabled={busy || ticked.length === 0}
            onClick={() => void decide(view, true)}
          >
            <Trans>Approve</Trans>
          </Button>
        </div>
      </div>
    </AuthPage>
  );
}
