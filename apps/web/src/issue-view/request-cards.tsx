import type { components } from "@gremlet/api-client";
import { Button } from "@gremlet/ui/components/button";
import { Input } from "@gremlet/ui/components/input";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { useQueryClient } from "@tanstack/react-query";
import { Copy, Diamond } from "lucide-react";
import { useContext, useEffect, useId, useRef, useState } from "react";
import { ApiSessionContext } from "../api-session";
import { useCompany } from "../company/queries";
import { CapacityNote, capacityOf, HireFacts } from "../company/staffing/hire-card";
import { previewOf } from "../company/staffing/staffing-api";
import { Time } from "./conversation";
import { viewKey } from "./queries";
import {
  type Approval,
  type Ask,
  argumentsText,
  attempt,
  irreversibleGates,
  myRequestsKey,
  type Request,
  requestId,
} from "./requests";
import { RuleChange } from "./rule-change";

type Schemas = components["schemas"];

const gateAsks = {
  hire: msg`asks to hire`,
  permission_change: msg`asks to change permissions`,
  delete: msg`asks to delete`,
  spend: msg`asks to spend`,
  merge: msg`asks to merge`,
  publish: msg`asks to publish`,
  external_message: msg`asks to send a message outside the organization`,
  deploy: msg`asks to deploy`,
  harness_permission: msg`asks for permission`,
  context_change: msg`asks to change the rules`,
} satisfies Record<Schemas["Gate"], ReturnType<typeof msg>>;

export const requestElementId = (id: string) => `request-${id}`;

const field =
  "block w-full rounded-lg border border-input bg-background px-3 py-2 text-sm outline-none placeholder:text-muted-foreground focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60 max-[760px]:text-base";

export function Requests({
  issueId,
  requests,
  teamName,
  agentName,
  memberName,
}: {
  issueId: string;
  requests: Request[];
  teamName: string;
  agentName: (id: string | null) => string;
  memberName: (id?: string | null) => string;
}) {
  const { t } = useLingui();
  const shown = useRef<string>(undefined);
  useEffect(() => {
    const hash = window.location.hash.slice(1);
    if (!hash || shown.current === hash || requests.length === 0) return;
    const card = document.getElementById(hash);
    if (!card?.matches("[data-request]")) return;
    shown.current = hash;
    card.scrollIntoView({ block: "center" });
    card.focus({ preventScroll: true });
  }, [requests]);
  if (requests.length === 0) return null;
  return (
    <section aria-label={t`Waiting for a person`} className="space-y-3 px-3 pb-4 sm:px-5">
      {requests.map((request) => (
        <RequestCard
          key={requestId(request)}
          issueId={issueId}
          request={request}
          teamName={teamName}
          agentName={agentName}
          memberName={memberName}
        />
      ))}
    </section>
  );
}

export function RequestCard({
  issueId,
  request,
  teamName,
  agentName,
  memberName,
  issue,
}: {
  issueId: string;
  request: Request;
  teamName: string;
  agentName: (id: string | null) => string;
  memberName: (id?: string | null) => string;
  issue?: React.ReactNode;
}) {
  return request.type === "ask" ? (
    <AskCard
      issueId={issueId}
      ask={request.ask}
      teamName={teamName}
      memberName={memberName}
      issue={issue}
    />
  ) : (
    <ApprovalCard
      issueId={issueId}
      approval={request.approval}
      agentName={agentName}
      memberName={memberName}
      issue={issue}
    />
  );
}

function useAct(issueId: string) {
  const { t } = useLingui();
  const company = useCompany();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  async function act(send: () => Promise<{ response: Response; error?: unknown }>) {
    if (busy) return false;
    setBusy(true);
    setError(undefined);
    try {
      const { response, error: problem } = await send();
      if (response.ok) return true;
      const detail = (problem as Schemas["Problem"] | undefined)?.detail;
      setError(detail || t`That did not go through. Try again.`);
      return false;
    } catch {
      setError(t`That did not go through. Try again.`);
      return false;
    } finally {
      setBusy(false);
      void cache.invalidateQueries({ queryKey: viewKey(company, issueId) });
      void cache.invalidateQueries({ queryKey: myRequestsKey(company) });
      void cache.invalidateQueries({ queryKey: company.key("context") });
    }
  }
  return { busy, error, act, request: () => company.request() };
}

function Card({
  id,
  kind,
  who,
  title,
  titleId,
  issue,
  children,
  onKeyDown,
}: {
  id: string;
  kind: string;
  who: React.ReactNode;
  issue?: React.ReactNode;
  title: React.ReactNode;
  titleId: string;
  children: React.ReactNode;
  onKeyDown?: React.KeyboardEventHandler<HTMLElement>;
}) {
  return (
    <article
      id={requestElementId(id)}
      tabIndex={-1}
      aria-labelledby={titleId}
      data-request={kind}
      onKeyDown={onKeyDown}
      className="min-w-0 rounded-xl border border-status-needs-you/50 bg-background p-3 shadow-xs outline-none focus-visible:ring-2 focus-visible:ring-ring sm:p-4"
    >
      <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
        <Diamond aria-hidden className="size-3 shrink-0 fill-current text-status-needs-you" />
        <span className="min-w-0">{who}</span>
      </p>
      <h3 id={titleId} className="mt-1 font-semibold wrap-anywhere whitespace-pre-wrap">
        {title}
      </h3>
      {issue}
      <div className="mt-3 space-y-3">{children}</div>
    </article>
  );
}

function Facts({ children }: { children: React.ReactNode }) {
  return <dl className="grid gap-x-3 gap-y-1 text-sm sm:grid-cols-[auto_1fr]">{children}</dl>;
}

function Fact({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <>
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 wrap-anywhere">{children}</dd>
    </>
  );
}

function Who({
  issueId,
  mine,
  responsible,
  memberName,
  verb,
}: {
  issueId: string;
  mine: boolean;
  responsible: string;
  memberName: (id?: string | null) => string;
  verb: "answer" | "decide";
}) {
  const { t } = useLingui();
  const session = useContext(ApiSessionContext);
  const company = useCompany();
  const { busy, error, act, request } = useAct(issueId);
  const name = memberName(responsible);
  const mayTakeOver = !mine && (company.role === "owner" || company.role === "admin");
  if (mine) {
    return (
      <p className="text-sm text-muted-foreground">
        {verb === "answer"
          ? t`You answer this: you are responsible for this issue.`
          : t`You decide this: you are responsible for this issue.`}
      </p>
    );
  }
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-lg bg-muted/60 px-3 py-2">
      <p className="min-w-0 flex-1 basis-56 text-sm" data-reason>
        {verb === "answer"
          ? t`Only ${name} can answer: they are responsible for this issue.`
          : t`Only ${name} can decide: they are responsible for this issue.`}{" "}
        {!mayTakeOver && <Trans>An owner or admin can take the issue over.</Trans>}
      </p>
      {mayTakeOver && session && (
        <Button
          variant="outline"
          size="sm"
          disabled={busy}
          onClick={() =>
            void act(() => {
              const { client, header } = request();
              return client.POST("/v1/issues/{issue}/update", {
                params: { header, path: { issue: issueId } },
                body: { responsible_member_id: session.memberId },
              });
            })
          }
        >
          <Trans>Take over this issue</Trans>
        </Button>
      )}
      {error && (
        <p role="alert" className="basis-full text-sm text-destructive">
          {error}
        </p>
      )}
    </div>
  );
}

function AskCard({
  issueId,
  ask,
  teamName,
  memberName,
  issue,
}: {
  issueId: string;
  ask: Ask;
  teamName: string;
  memberName: (id?: string | null) => string;
  issue?: React.ReactNode;
}) {
  const { t } = useLingui();
  const titleId = useId();
  const session = useContext(ApiSessionContext);
  const mine = ask.answerable_by_member_id === session?.memberId;
  const { busy, error, act, request } = useAct(issueId);
  const [text, setText] = useState("");
  const [secret, setSecret] = useState("");
  const disabled = !mine || busy;
  const note = text.trim() || undefined;
  const capacity = ask.kind === "manual_step" ? capacityOf(ask.prompt) : undefined;

  const answer = (body: { choice?: string; text?: string; secret?: string; done?: boolean }) =>
    act(() => {
      const { client, header } = request();
      return client.POST("/v1/asks/{id}/answer", {
        params: { header, path: { id: ask.id } },
        body,
      });
    });

  const who = capacity
    ? t`Cannot hire yet · ${teamName}`
    : ask.kind === "question"
      ? t`${teamName} asks a question`
      : ask.kind === "secret"
        ? t`${teamName} asks for a secret`
        : t`${teamName} asks you to do a step`;
  const since = (
    <>
      {who} · <Time at={ask.created_at} />
    </>
  );

  return (
    <Card
      id={ask.id}
      kind={ask.kind}
      who={since}
      title={capacity ? t`No worker can run a ${capacity.childKey} team` : ask.prompt}
      titleId={titleId}
      issue={issue}
      onKeyDown={(event) => {
        if (ask.kind !== "question" || disabled) return;
        const target = event.target as HTMLElement;
        if (target.closest("input, textarea")) return;
        const option = /^[1-9]$/.test(event.key) ? ask.options[Number(event.key) - 1] : undefined;
        if (!option) return;
        event.preventDefault();
        void answer({ choice: option.label, text: note });
      }}
    >
      {capacity && <CapacityNote missing={capacity.missing} />}
      {ask.kind === "question" && ask.options.length > 0 && (
        <ul aria-label={t`Answers`} className="grid gap-2 sm:grid-cols-2">
          {ask.options.map((option, index) => (
            <li key={option.label} className="min-w-0">
              <Button
                variant={index === 0 ? "default" : "outline"}
                className="h-auto w-full justify-start whitespace-normal py-1.5 text-left"
                disabled={disabled}
                aria-describedby={`${titleId}-effect-${index}`}
                aria-keyshortcuts={index < 9 ? String(index + 1) : undefined}
                onClick={() => void answer({ choice: option.label, text: note })}
              >
                {index < 9 && (
                  <kbd className="font-mono text-xs opacity-70" aria-hidden>
                    {index + 1}
                  </kbd>
                )}
                <span className="min-w-0 wrap-anywhere">{option.label}</span>
              </Button>
              <p
                id={`${titleId}-effect-${index}`}
                className="mt-1 px-1 text-xs text-muted-foreground wrap-anywhere"
              >
                {option.effect}
              </p>
            </li>
          ))}
        </ul>
      )}
      {ask.kind === "secret" && (
        <>
          <p className="text-sm text-muted-foreground">
            {t`Stored as the secret ${ask.secret_name ?? ""} of this issue. It is never shown again.`}{" "}
            <Trans>If a program prints the value, it enters the transcript.</Trans>
          </p>
          <form
            className="flex flex-wrap gap-2"
            onSubmit={(event) => {
              event.preventDefault();
              if (!secret) return;
              void answer({ secret }).then((done) => done && setSecret(""));
            }}
          >
            <label htmlFor={`${titleId}-secret`} className="sr-only">
              {ask.secret_name ?? t`Secret`}
            </label>
            <Input
              id={`${titleId}-secret`}
              type="password"
              autoComplete="off"
              spellCheck={false}
              placeholder={ask.secret_name ?? t`Secret value`}
              className="min-w-0 flex-1 basis-48 font-mono"
              value={secret}
              disabled={disabled}
              onChange={(event) => setSecret(event.target.value)}
            />
            <Button type="submit" disabled={disabled || !secret}>
              <Trans>Save</Trans>
            </Button>
          </form>
        </>
      )}
      {ask.kind === "manual_step" && ask.command && (
        <div className="flex items-start gap-2 rounded-lg bg-muted px-3 py-2">
          <pre className="min-w-0 flex-1 overflow-x-auto font-mono text-xs whitespace-pre-wrap wrap-anywhere">
            {ask.command}
          </pre>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={t`Copy the command`}
            onClick={() => void navigator.clipboard?.writeText(ask.command ?? "")}
          >
            <Copy aria-hidden />
          </Button>
        </div>
      )}
      {ask.kind !== "secret" && (
        <div className="space-y-2">
          <label htmlFor={`${titleId}-text`} className="sr-only">
            {ask.kind === "manual_step" ? t`Note` : t`Your answer`}
          </label>
          <textarea
            id={`${titleId}-text`}
            rows={2}
            value={text}
            disabled={disabled}
            placeholder={
              ask.kind === "manual_step"
                ? t`Add a note (optional)`
                : ask.options.length > 0
                  ? t`Add a note to your choice, or answer in your own words`
                  : t`Your answer`
            }
            onChange={(event) => setText(event.target.value)}
            className={`${field} min-h-16 resize-y`}
          />
          <div className="flex flex-wrap items-center justify-end gap-2">
            {ask.kind === "manual_step" ? (
              <Button disabled={disabled} onClick={() => void answer({ done: true, text: note })}>
                <Trans>Done</Trans>
              </Button>
            ) : (
              <Button
                variant={ask.options.length > 0 ? "outline" : "default"}
                disabled={disabled || !note}
                onClick={() => void answer({ text: note })}
              >
                {ask.options.length > 0 ? (
                  <Trans>Send this answer instead</Trans>
                ) : (
                  <Trans>Send answer</Trans>
                )}
              </Button>
            )}
          </div>
          <p className="text-xs text-muted-foreground">
            <Trans>Answering starts a run so the team can continue.</Trans>
          </p>
        </div>
      )}
      <Who
        issueId={issueId}
        mine={mine}
        responsible={ask.answerable_by_member_id}
        memberName={memberName}
        verb="answer"
      />
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
    </Card>
  );
}

function ApprovalCard({
  issueId,
  approval,
  agentName,
  memberName,
  issue,
}: {
  issueId: string;
  approval: Approval;
  agentName: (id: string | null) => string;
  memberName: (id?: string | null) => string;
  issue?: React.ReactNode;
}) {
  const { i18n, t } = useLingui();
  const titleId = useId();
  const session = useContext(ApiSessionContext);
  const { busy, error, act, request } = useAct(issueId);
  const [note, setNote] = useState("");
  const [confirming, setConfirming] = useState(false);
  const mine = approval.decidable_by_member_id === session?.memberId;
  const expired = Date.parse(approval.expires_at) <= Date.now();
  const disabled = !mine || expired || busy;
  const agent = agentName(approval.requested_by_agent || null);
  const harness = approval.gate === "harness_permission";
  const irreversible = Boolean(approval.gate && irreversibleGates.has(approval.gate));
  const tried = attempt(approval);
  const hire = approval.gate === "hire" ? previewOf(approval.base) : undefined;

  const decide = (decision: Schemas["ApprovalDecision"]) =>
    act(() => {
      const { client, header } = request();
      return client.POST("/v1/approvals/{id}/decide", {
        params: { header, path: { id: approval.id } },
        body: { decision, note: note.trim() || undefined },
      });
    });

  const who = harness
    ? t`${agent} tried to use ${tried.tool}`
    : approval.gate
      ? `${agent} ${i18n._(gateAsks[approval.gate])}`
      : t`${agent} asks for approval`;

  return (
    <Card
      id={approval.id}
      kind={harness ? "permission" : "approval"}
      who={
        <>
          {who} · <Time at={approval.created_at} />
        </>
      }
      title={harness ? t`Allow ${agent} to use ${tried.tool}?` : approval.summary}
      titleId={titleId}
      issue={issue}
    >
      <Facts>
        {harness ? (
          <>
            <Fact label={t`Tool`}>
              <code className="font-mono text-xs">{tried.tool}</code>
            </Fact>
            {tried.target && (
              <Fact label={t`Target`}>
                <code className="font-mono text-xs whitespace-pre-wrap" data-target>
                  {tried.target}
                </code>
              </Fact>
            )}
            <Fact label={t`Approving`}>
              <Trans>allows this exact call once, the next time the agent makes it.</Trans>
            </Fact>
          </>
        ) : (
          <>
            <Fact label={t`Operation`}>
              <code className="font-mono text-xs">{approval.operation}</code>
            </Fact>
            <Fact label={t`Approving`}>
              <Trans>runs this call once, exactly as shown, as the team.</Trans>
            </Fact>
          </>
        )}
        <Fact label={t`Expires`}>
          <Time at={approval.expires_at} />
          {expired && <> · {t`This approval expired; the call will not run.`}</>}
        </Fact>
      </Facts>
      {approval.gate === "context_change" && <RuleChange approval={approval} />}
      {hire && <HireFacts preview={hire} />}
      {!harness || !tried.target ? (
        <details className="group" open={approval.gate !== "context_change"}>
          <summary className="cursor-pointer text-xs text-muted-foreground max-[760px]:flex max-[760px]:min-h-11 max-[760px]:items-center">
            <Trans>Arguments</Trans>
          </summary>
          <pre
            className="mt-1 max-h-60 overflow-auto rounded-lg bg-muted px-3 py-2 font-mono text-xs whitespace-pre-wrap wrap-anywhere"
            data-arguments
          >
            {argumentsText(approval.arguments)}
          </pre>
        </details>
      ) : null}
      <label htmlFor={`${titleId}-note`} className="sr-only">
        <Trans>Note</Trans>
      </label>
      <textarea
        id={`${titleId}-note`}
        rows={2}
        value={note}
        disabled={disabled}
        placeholder={t`Add a note for the team (optional)`}
        onChange={(event) => setNote(event.target.value)}
        className={`${field} min-h-16 resize-y`}
      />
      <div className="flex flex-wrap items-center justify-end gap-2">
        {confirming ? (
          <>
            <Button variant="outline" disabled={busy} onClick={() => setConfirming(false)}>
              <Trans>Cancel</Trans>
            </Button>
            <Button
              disabled={disabled}
              className="h-auto whitespace-normal py-1.5 text-left"
              onClick={() => void decide("approve").then(() => setConfirming(false))}
            >
              {approval.summary}
            </Button>
          </>
        ) : (
          <>
            <Button variant="outline" disabled={disabled} onClick={() => void decide("reject")}>
              {approval.gate === "context_change" ? <Trans>Decline</Trans> : <Trans>Deny</Trans>}
            </Button>
            <Button
              disabled={disabled}
              onClick={() => (irreversible ? setConfirming(true) : void decide("approve"))}
            >
              <Trans>Approve</Trans>
            </Button>
          </>
        )}
      </div>
      {confirming && (
        <p className="text-right text-xs text-muted-foreground">
          <Trans>This cannot be undone. Press the action again to approve it.</Trans>
        </p>
      )}
      <Who
        issueId={issueId}
        mine={mine}
        responsible={approval.decidable_by_member_id}
        memberName={memberName}
        verb="decide"
      />
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
    </Card>
  );
}
