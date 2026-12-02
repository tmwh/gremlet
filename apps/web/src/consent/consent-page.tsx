import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { useEffect, useRef, useState } from "react";
import { AuthPage, AuthStatus } from "../auth-page";
import { initialScopes, OrganizationChoice, ScopeChoice } from "../device/grant-parts";
import { getInstanceUrl } from "../instance-config";
import { navigateAway } from "../safe-link";
import { SignInForm } from "../sign-in-form";
import { useWebAuth } from "../web-auth";
import {
  approveConsent,
  ConsentError,
  type ConsentRequest,
  denyConsent,
  lookupConsent,
} from "./consent-api";

const phoneButton = "max-[760px]:min-h-11";
const titleClass = "text-xl font-semibold";
const hostName = /^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+(:\d{1,5})?$/i;
const sameMachine = /^(127\.0\.0\.1|localhost|\[::1\])(:\d+)?$/i;

type View =
  | { kind: "checking"; organizationName: string }
  | { kind: "invalid" }
  | { kind: "failed"; organizationId: string }
  | { kind: "review"; request: ConsentRequest; ticked: string[]; notice?: string }
  | {
      kind: "sending";
      decision: "approved" | "denied";
      host: string;
    };

const hostOf = (address: string) => {
  try {
    return new URL(address).host;
  } catch {
    return "";
  }
};

/** Whether an answer goes back to the very address the app registered: the scheme, the host and the path, with no prefix tricks. */
const returnsTo = (answer: string, registered: string) => {
  try {
    const sent = new URL(answer);
    const back = new URL(registered);
    return (
      sent.protocol === back.protocol && sent.host === back.host && sent.pathname === back.pathname
    );
  } catch {
    return false;
  }
};

/** The host the answer goes to: the largest line of the page, as the platform gives it. */
function ReturnHost({ host }: { host: string }) {
  return (
    <div className="space-y-1" data-return-host-block>
      <p className="text-muted-foreground">
        <Trans>After you answer, you are sent to</Trans>
      </p>
      <p className="font-mono text-[22px] leading-snug font-bold wrap-anywhere" data-return-host>
        {host}
      </p>
      {sameMachine.test(host) && (
        <p className="text-muted-foreground">
          <Trans>A program on this computer.</Trans>
        </p>
      )}
    </div>
  );
}

/** /oauth/consent: an app asks to act as the member. Outside the shell, on the sign-in card. */
export function ConsentPage({
  request,
  error,
  redirectHost,
}: {
  request?: string;
  error?: string;
  redirectHost?: string;
}) {
  const auth = useWebAuth();
  const instance = getInstanceUrl();
  const title = <Trans>Connect an app to Gremlet?</Trans>;
  if (error !== undefined) return <ConsentRefused error={error} redirectHost={redirectHost} />;
  if (!auth || !instance) {
    return (
      <AuthPage
        title={title}
        titleClassName={titleClass}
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
        title={title}
        titleClassName={titleClass}
        description={<Trans>This instance is not set up yet.</Trans>}
      />
    );
  }
  if (auth.state.kind === "signed-out") {
    return (
      <AuthPage
        title={title}
        titleClassName={titleClass}
        description={<Trans>Sign in here first. Then this page asks about the app.</Trans>}
      >
        <SignInForm />
      </AuthPage>
    );
  }
  return (
    <ConsentAnswer
      origin={instance.origin}
      organizations={auth.state.info.organizations}
      request={request}
    />
  );
}

/** An app that cannot be trusted: fixed words, no call, no link to the app, nothing the address carries but a host name. */
export function ConsentRefused({ error, redirectHost }: { error: string; redirectHost?: string }) {
  const mismatch = error === "redirect_mismatch";
  const host = redirectHost && hostName.test(redirectHost) ? redirectHost : undefined;
  return (
    <AuthPage title={<Trans>Connect an app to Gremlet?</Trans>} titleClassName={titleClass}>
      <div
        className="space-y-3 text-sm"
        role="alert"
        data-consent-error={mismatch ? "redirect_mismatch" : "unknown_client"}
      >
        {mismatch ? (
          <>
            <p>
              <Trans>
                This app asked to send you somewhere it did not register. Nothing was allowed, and
                you are not sent there. An app may send people back only to an address it
                registered. If you did not start this yourself, someone may be using the app's name:
                close this page.
              </Trans>
            </p>
            {host && (
              <p data-refused-host>
                <Trans>It asked to send you to {host}.</Trans>
              </p>
            )}
          </>
        ) : (
          <p>
            <Trans>
              Gremlet does not know this app. Nothing was allowed, and you are not sent back to it.
              The app is not registered here, or Gremlet could not read what it publishes about
              itself. Start again from the app. If this page comes back, the app's maker has to fix
              it.
            </Trans>
          </p>
        )}
      </div>
    </AuthPage>
  );
}

export function ConsentAnswer({
  origin,
  organizations,
  request: id,
  go = navigateAway,
}: {
  origin: string;
  organizations: { id: string; name: string; role: string }[];
  request?: string;
  go?: (address: string) => boolean | undefined;
}) {
  const { t } = useLingui();
  const first = organizations[0];
  const [view, setView] = useState<View>(
    id && first ? { kind: "checking", organizationName: first.name } : { kind: "invalid" },
  );
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string>();
  const turn = useRef(0);
  const nameOf = (organizationId: string) =>
    organizations.find((entry) => entry.id === organizationId)?.name ?? "";

  async function read(organizationId: string, notice?: string, keep?: View) {
    if (!id) return;
    const mine = ++turn.current;
    setProblem(undefined);
    setView({ kind: "checking", organizationName: nameOf(organizationId) });
    try {
      const request = await lookupConsent(origin, organizationId, id);
      if (mine !== turn.current) return;
      setView({ kind: "review", request, ticked: initialScopes(request.scopes), notice });
    } catch (error) {
      if (mine !== turn.current) return;
      if (keep?.kind === "review") {
        setView(keep);
        setProblem(
          t`Could not check the request in ${nameOf(organizationId)}, so this is still for ${keep.request.organization.name}. Choose it again to try once more.`,
        );
        return;
      }
      const status = error instanceof ConsentError ? error.status : 0;
      if (status === 404) setView({ kind: "invalid" });
      else setView({ kind: "failed", organizationId });
    }
  }

  const reading = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the request is read once, when the page opens
  useEffect(() => {
    if (!id || !first || reading.current) return;
    reading.current = true;
    void read(first.id);
  }, []);

  const expires = view.kind === "review" ? view.request.expires_at : undefined;
  useEffect(() => {
    if (!expires) return;
    const wait = Date.parse(expires) - Date.now();
    const timer = setTimeout(() => setView({ kind: "invalid" }), Math.max(0, wait));
    return () => clearTimeout(timer);
  }, [expires]);

  async function decide(review: Extract<View, { kind: "review" }>, approve: boolean) {
    if (busy) return;
    setBusy(true);
    setProblem(undefined);
    try {
      const { request, ticked } = review;
      const decided = approve
        ? await approveConsent(
            origin,
            request,
            request.scopes
              .filter((scope) => scope.requested && ticked.includes(scope.name))
              .map((scope) => scope.name),
          )
        : await denyConsent(origin, request);
      if (!returnsTo(decided.redirect_to, request.redirect_uri)) {
        setView({ kind: "invalid" });
        return;
      }
      turn.current++;
      setView({
        kind: "sending",
        decision: approve ? "approved" : "denied",
        host: hostOf(request.redirect_uri),
      });
      if (go(decided.redirect_to) === false) setView({ kind: "invalid" });
    } catch (error) {
      const status = error instanceof ConsentError ? error.status : 0;
      if (status === 404) setView({ kind: "invalid" });
      else if (status === 409)
        void read(
          review.request.organization.id,
          t`This request was decided or expired in the meantime. Nothing was allowed. It is read again for ${review.request.organization.name}, and this is what it shows now.`,
        );
      else
        setProblem(approve ? t`Could not allow it. Try again.` : t`Could not deny it. Try again.`);
    } finally {
      setBusy(false);
    }
  }

  const title = <Trans>Connect an app to Gremlet?</Trans>;
  if (!first) {
    return (
      <AuthPage
        title={title}
        titleClassName={titleClass}
        description={<Trans>You are not a member of an organization here.</Trans>}
      />
    );
  }
  if (view.kind === "checking") {
    return (
      <AuthPage title={title} titleClassName={titleClass}>
        <p role="status" className="text-sm text-muted-foreground" data-consent-state="checking">
          {view.organizationName ? (
            <Trans>Checking the request in {view.organizationName}…</Trans>
          ) : (
            <Trans>Checking the request…</Trans>
          )}
        </p>
      </AuthPage>
    );
  }
  if (view.kind === "invalid" || view.kind === "failed") {
    return (
      <AuthPage title={title} titleClassName={titleClass}>
        <div className="space-y-4 text-sm" data-consent-state={view.kind}>
          <p role="alert">
            {view.kind === "invalid" ? (
              <Trans>This request is no longer valid. Go back to the app and start again.</Trans>
            ) : (
              <Trans>Could not check the request. Nothing was allowed.</Trans>
            )}
          </p>
          {view.kind === "failed" && (
            <Button
              type="button"
              variant="outline"
              className={phoneButton}
              onClick={() => void read(view.organizationId)}
            >
              <Trans>Try again</Trans>
            </Button>
          )}
        </div>
      </AuthPage>
    );
  }
  if (view.kind === "sending") {
    return (
      <AuthPage title={<Trans>Sending you to {view.host}…</Trans>} titleClassName={titleClass}>
        <p role="status" className="text-sm" data-consent-state={view.decision}>
          {view.decision === "approved" ? (
            <Trans>You allowed it.</Trans>
          ) : (
            <Trans>You denied it. Nothing was allowed.</Trans>
          )}
        </p>
      </AuthPage>
    );
  }

  const { request, ticked } = view;
  const host = hostOf(request.redirect_uri);
  const { client } = request;
  const grantedElevated = request.scopes.filter(
    (scope) => scope.requested && scope.elevated && ticked.includes(scope.name),
  );
  return (
    <AuthPage
      title={title}
      titleClassName={titleClass}
      description={<Trans>It asks to use Gremlet's tools as you.</Trans>}
    >
      <div className="space-y-5 text-sm" data-consent-state="review">
        <ReturnHost host={host} />
        {client.kind === "registered" ? (
          <p
            className="rounded-lg border border-destructive/40 bg-destructive/10 p-3"
            data-client-kind="registered"
          >
            <strong>
              <Trans>Not verified.</Trans>
            </strong>{" "}
            <Trans>
              It calls itself “{client.name}”. The app chose that name itself, and nothing proves
              who made it, whatever it is called. Allow it only if you started this yourself, just
              now, and {host} is where you expect to go.
            </Trans>
          </p>
        ) : (
          <div data-client-kind={client.kind}>
            <p>
              <Trans>It calls itself “{client.name}”.</Trans>
            </p>
            {client.kind === "metadata_document" && client.host && (
              <p className="text-muted-foreground">
                <Trans>Published at {client.host}.</Trans>
                {client.host !== host && (
                  <>
                    {" "}
                    <strong className="text-foreground" data-other-host>
                      <Trans>It sends you to another host than the one it is published at.</Trans>
                    </strong>
                  </>
                )}
              </p>
            )}
          </div>
        )}
        {view.notice && <p role="status">{view.notice}</p>}
        <OrganizationChoice
          organizations={organizations}
          chosen={request.organization}
          disabled={busy}
          name="consent-organization"
          problem={problem}
          onChoose={(organizationId) => void read(organizationId, undefined, view)}
          explanation={
            <Trans>
              The app will work in the one you choose and in no other. What it may do is listed for
              that one.
            </Trans>
          }
        />
        <ScopeChoice
          scopes={request.scopes}
          ticked={ticked}
          disabled={busy}
          asked={<Trans>What the app asked for. Only what is ticked is granted.</Trans>}
          elevatedNote={<Trans>Elevated: only for an app you would trust with this.</Trans>}
          nothingAllowed={
            <Trans>
              Your role in {request.organization.name} allows nothing of what the app asks for.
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
              The app will hold these elevated scopes, which change what teams may do or where they
              run: {grantedElevated.map((scope) => scope.name).join(", ")}. It can use them as you.
            </Trans>
          </p>
        )}
        <p className="text-muted-foreground">
          <Trans>
            The app will act as you in {request.organization.name}, within the scopes you choose. It
            reaches Gremlet's tools for MCP clients and nothing else. It cannot sign in as you, make
            tokens or change your password. It keeps this until you revoke it in Settings → Tokens,
            and asks you to sign in again after 90 days.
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
            <Trans>Allow</Trans>
          </Button>
        </div>
        <p className="text-muted-foreground">
          <Trans>Either answer sends you to {host}. To go nowhere, close this page.</Trans>
        </p>
      </div>
    </AuthPage>
  );
}
