import { Button } from "@gremlet/ui/components/button";
import { msg } from "@lingui/core/macro";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import {
  ArrowDown,
  Brain,
  ChevronRight,
  CircleAlert,
  Clock,
  CornerDownRight,
  FilePen,
  FileText,
  History,
  Info,
  LoaderCircle,
  ShieldCheck,
  ShieldQuestion,
  ShieldX,
  Terminal,
  TriangleAlert,
  UsersRound,
  Zap,
} from "lucide-react";
import { type ReactNode, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ApiSessionContext } from "../api-session";
import { Gremlin } from "../company/teams/gremlin";
import { isInlineImage } from "./attachment-type";
import { CompactionLine } from "./compaction-line";
import {
  type Comment,
  type Entry,
  type RunEntry,
  SESSION_RESEEDED,
  type SessionFilter,
  type Step,
  wholeSession,
} from "./conversation-model";
import { ChangeCounts, FileDiff } from "./diff-view";
import { type Attachment, useAttachmentContent } from "./queries";

export type Names = {
  agent: (id: string | null) => { name: string; role: string; seed: string; lead: boolean };
  member: (id?: string | null) => string;
};

const pageSize = 150;

const sourceLabels: Record<string, ReturnType<typeof msg>> = {
  assignment: msg`assignment`,
  comment: msg`a comment`,
  ask_answered: msg`an answer`,
  approval_decided: msg`an approval`,
  review_decided: msg`a review`,
  sub_issue: msg`a sub-issue`,
  timer: msg`a timer`,
  command_exit: msg`a finished command`,
  ci_result: msg`a CI result`,
  resume: msg`a resume`,
};

const outcomeLabels: Record<string, ReturnType<typeof msg>> = {
  finished: msg`Finished`,
  waiting: msg`Waiting`,
  needs_you: msg`Needs you`,
  failed: msg`Failed`,
  stopped: msg`Stopped`,
};

export const deliveryLabels = {
  trigger: msg`Message`,
  steer: msg`Steer`,
  interrupt: msg`Interrupt`,
  queue: msg`Queued`,
};

export function duration(ms: number) {
  const seconds = Math.max(0, Math.round(ms / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ${String(seconds % 60).padStart(2, "0")}s`;
  return `${Math.floor(minutes / 60)}h ${String(minutes % 60).padStart(2, "0")}m`;
}

export function Conversation({
  entries,
  opening,
  attachments,
  names,
  live,
  filter = wholeSession,
}: {
  entries: Entry[];
  opening: ReactNode;
  attachments: Map<string, Attachment[]>;
  names: Names;
  live: boolean;
  filter?: SessionFilter;
}) {
  const { t } = useLingui();
  const scroller = useRef<HTMLDivElement>(null);
  const [stick, setStick] = useState(true);
  const [shown, setShown] = useState(pageSize);
  const hidden = Math.max(0, entries.length - shown);
  const last = entries.at(-1);
  const signature = `${entries.length}:${last?.type === "message" ? last.text.length : 0}:${last?.type === "work" ? last.steps.length : 0}`;

  useLayoutEffect(() => {
    if (!signature) return;
    const element = scroller.current;
    if (element && stick) element.scrollTop = element.scrollHeight;
  }, [signature, stick]);

  return (
    <div className="relative min-h-0">
      <div
        ref={scroller}
        role="log"
        aria-label={t`Conversation`}
        aria-live="off"
        onScroll={(event) => {
          const element = event.currentTarget;
          setStick(element.scrollHeight - element.scrollTop - element.clientHeight < 48);
        }}
        className="max-h-[min(68dvh,60rem)] min-h-64 space-y-4 overflow-y-auto px-3 max-[760px]:max-h-none max-[760px]:min-h-0 max-[760px]:overflow-visible py-4 outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset sm:px-5"
      >
        {hidden > 0 ? (
          <div className="flex justify-center">
            <Button
              variant="outline"
              size="sm"
              onClick={() => setShown((count) => count + pageSize)}
            >
              <Trans>Show {Math.min(hidden, pageSize)} earlier entries</Trans>
            </Button>
          </div>
        ) : (
          opening
        )}
        {entries.slice(hidden).map((entry) => (
          <EntryView
            key={entry.id}
            entry={entry}
            names={names}
            attachments={attachments}
            filter={filter}
          />
        ))}
      </div>
      {!stick && (
        <Button
          size="sm"
          variant={live ? "default" : "secondary"}
          className="absolute bottom-3 left-1/2 -translate-x-1/2 rounded-full shadow-md"
          onClick={() => {
            const element = scroller.current;
            if (element) element.scrollTop = element.scrollHeight;
            setStick(true);
          }}
        >
          <ArrowDown aria-hidden />
          {live ? <Trans>Jump to live</Trans> : <Trans>Jump to latest</Trans>}
        </Button>
      )}
    </div>
  );
}

function EntryView({
  entry,
  names,
  attachments,
  filter,
}: {
  entry: Entry;
  names: Names;
  attachments: Map<string, Attachment[]>;
  filter: SessionFilter;
}) {
  switch (entry.type) {
    case "run":
      return <RunDivider run={entry} />;
    case "message":
      return <AgentMessage entry={entry} names={names} />;
    case "work":
      return <Work entry={entry} names={names} filter={filter} />;
    case "comment":
      return (
        <PersonMessage
          comment={entry.comment}
          name={names.member(entry.comment.author_member_id)}
          receipt={<Receipt comment={entry.comment} source={entry.readAt?.source} />}
          attachments={attachments.get(entry.comment.id) ?? []}
        />
      );
    case "notice":
      return <Notice entry={entry} />;
    case "compaction":
      return (
        <CompactionLine
          trigger={entry.trigger}
          tokensBefore={entry.tokensBefore}
          tokensAfter={entry.tokensAfter}
          summary={entry.summary}
          at={entry.at}
        />
      );
    case "permission":
      return <PermissionLine entry={entry} names={names} />;
  }
}

export function Time({ at }: { at: string }) {
  const { i18n } = useLingui();
  if (!at) return null;
  const date = new Date(at);
  return (
    <time dateTime={at} title={i18n.date(date, { dateStyle: "medium", timeStyle: "medium" })}>
      {i18n.date(date, { timeStyle: "short" })}
    </time>
  );
}

function RunDivider({ run }: { run: RunEntry }) {
  const { i18n } = useLingui();
  const number = run.number;
  const source = run.sources.length
    ? new Intl.ListFormat(i18n.locale).format(
        run.sources.map((value) => (sourceLabels[value] ? i18n._(sourceLabels[value]) : value)),
      )
    : null;
  const outcome = run.outcome ? i18n._(outcomeLabels[run.outcome] ?? msg`Ended`) : null;
  const compactions = run.compactions > 0 && (
    <>
      <span aria-hidden>·</span>
      <span className="tabular-nums" data-run-compactions>
        <Plural value={run.compactions} one="# compaction" other="# compactions" />
      </span>
    </>
  );
  return (
    <div
      data-run={number}
      className="flex flex-wrap items-center gap-x-2 gap-y-1 border-t border-border pt-3 text-xs text-muted-foreground"
    >
      <span className="font-semibold text-foreground">
        <Trans>Run {number}</Trans>
      </span>
      {run.newSession && (
        <>
          <span aria-hidden>·</span>
          <span className="text-foreground" data-run-new-session>
            <Trans>new session</Trans>
          </span>
        </>
      )}
      {source && (
        <span>
          <Trans>started by {source}</Trans>
        </span>
      )}
      <span aria-hidden>·</span>
      <Time at={run.startedAt} />
      {run.endedAt ? (
        <>
          {outcome && (
            <>
              <span aria-hidden>·</span>
              <span className="text-foreground">{outcome}</span>
            </>
          )}
          {run.detail && <span className="wrap-anywhere">({run.detail})</span>}
          {run.durationMs !== undefined && (
            <>
              <span aria-hidden>·</span>
              <span className="tabular-nums">{duration(run.durationMs)}</span>
            </>
          )}
          {run.tokens > 0 && (
            <>
              <span aria-hidden>·</span>
              <span className="tabular-nums">
                <Trans>{i18n.number(run.tokens)} tokens</Trans>
              </span>
            </>
          )}
          {compactions}
          {run.note && <span className="basis-full text-foreground">{run.note}</span>}
        </>
      ) : (
        <span className="inline-flex items-center gap-1 rounded-full bg-status-working/15 px-2 py-0.5 font-medium text-status-working">
          <span
            className="size-1.5 rounded-full bg-current motion-safe:animate-pulse"
            aria-hidden
          />
          <Trans>Live</Trans>
        </span>
      )}
      {!run.endedAt && compactions}
    </div>
  );
}

function AgentMessage({
  entry,
  names,
}: {
  entry: Extract<Entry, { type: "message" }>;
  names: Names;
}) {
  const agent = names.agent(entry.agent);
  return (
    <article className="flex gap-3" aria-label={agent.name}>
      <Gremlin seed={agent.seed} />
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-baseline gap-x-2 text-sm">
          <span className="font-semibold">{agent.name}</span>
          {agent.role && <span className="text-xs text-muted-foreground">{agent.role}</span>}
          <span className="text-xs text-muted-foreground">
            <Time at={entry.at} />
          </span>
        </div>
        <p
          className="mt-1 text-sm leading-6 wrap-anywhere whitespace-pre-wrap"
          aria-busy={entry.streaming || undefined}
        >
          {entry.text}
          {entry.streaming && (
            <span
              className="ms-0.5 inline-block h-4 w-1.5 translate-y-0.5 bg-foreground/60 motion-safe:animate-pulse"
              aria-hidden
            />
          )}
        </p>
      </div>
    </article>
  );
}

function Work({
  entry,
  names,
  filter,
}: {
  entry: Extract<Entry, { type: "work" }>;
  names: Names;
  filter: SessionFilter;
}) {
  const [open, setOpen] = useState<boolean>();
  const expanded = open ?? (entry.live || filter.reasoning || filter.output);
  const count = entry.steps.length;
  const took = duration(Date.parse(entry.endedAt) - Date.parse(entry.startedAt));
  return (
    <div className="ms-11 rounded-lg border border-border bg-muted/30">
      <button
        type="button"
        aria-expanded={expanded}
        onClick={() => setOpen(!expanded)}
        className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-start text-sm text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
      >
        <ChevronRight
          aria-hidden
          className={`size-4 shrink-0 transition-transform ${expanded ? "rotate-90" : ""}`}
        />
        {entry.live ? (
          <Plural value={count} one="Working · # step so far" other="Working · # steps so far" />
        ) : (
          <Plural
            value={count}
            one={`Worked for ${took} · # step`}
            other={`Worked for ${took} · # steps`}
          />
        )}
      </button>
      {expanded && (
        <ol className="space-y-1 px-3 pb-3">
          {entry.steps.map((step) => (
            <StepRow key={step.id} step={step} names={names} filter={filter} />
          ))}
        </ol>
      )}
    </div>
  );
}

function StepRow({ step, names, filter }: { step: Step; names: Names; filter: SessionFilter }) {
  const { t } = useLingui();
  const agent = step.agent ? names.agent(step.agent) : null;
  const running = step.status === "running";
  const Icon = running
    ? LoaderCircle
    : step.kind === "reasoning"
      ? Brain
      : step.kind === "subagent"
        ? UsersRound
        : step.kind === "permission"
          ? ShieldQuestion
          : step.changes
            ? FilePen
            : Terminal;
  const failed =
    step.status === "error" || step.status === "denied" || step.status === "interrupted";
  const label =
    step.kind === "reasoning"
      ? running
        ? t`Thinking`
        : t`Thought`
      : step.kind === "permission"
        ? t`Asked to use ${step.name}`
        : step.name;
  const body = (
    <>
      <Icon
        aria-hidden
        className={`mt-0.5 size-4 shrink-0 ${running ? "text-status-working motion-safe:animate-spin" : failed ? "text-status-failed" : "text-muted-foreground"}`}
      />
      <span className="min-w-0 flex-1">
        <span className="font-medium">{label}</span>{" "}
        {step.target && (
          <code className="font-mono text-xs wrap-break-word text-muted-foreground">
            {step.target}
          </code>
        )}
        {step.changes && <ChangeCounts changes={step.changes} />}
        {agent && !agent.lead && (
          <span className="ms-2 text-xs text-muted-foreground">{agent.name}</span>
        )}
        {failed && (
          <span className="ms-2 text-xs text-status-failed">
            {step.status === "denied"
              ? t`denied`
              : step.status === "interrupted"
                ? t`interrupted`
                : t`failed`}
          </span>
        )}
      </span>
      <span className="shrink-0 text-xs text-muted-foreground tabular-nums">
        {running ? (
          <LiveClock since={step.at} />
        ) : step.durationMs !== undefined ? (
          duration(step.durationMs)
        ) : null}
      </span>
    </>
  );
  if (step.changes)
    return (
      <li className="text-sm" data-step-status={step.status}>
        <div className="flex items-start gap-2">{body}</div>
        <div className="mt-1 ms-6 space-y-2">
          {step.changes.map((change, index) => (
            <FileDiff
              // biome-ignore lint/suspicious/noArrayIndexKey: a patch can name one path twice
              key={index}
              change={change}
              applied={step.status !== "error" && step.status !== "denied"}
            />
          ))}
        </div>
        {step.text && step.status === "error" && (
          <pre className="mt-1 ms-6 max-h-40 overflow-auto rounded-md bg-background p-2 font-mono text-xs whitespace-pre-wrap wrap-anywhere">
            {step.text}
          </pre>
        )}
      </li>
    );
  if (!step.text)
    return (
      <li className="flex items-start gap-2 text-sm" data-step-status={step.status}>
        {body}
      </li>
    );
  const full = step.kind === "reasoning" ? filter.reasoning : filter.output;
  return (
    <li className="text-sm" data-step-status={step.status}>
      <details open={full}>
        <summary className="flex cursor-pointer list-none items-start gap-2 rounded outline-none focus-visible:ring-2 focus-visible:ring-ring">
          {body}
        </summary>
        <pre
          className={`mt-1 ms-6 overflow-auto rounded-md bg-background p-2 font-mono text-xs whitespace-pre-wrap wrap-anywhere ${filter.output ? "" : "max-h-64"}`}
        >
          {step.text}
        </pre>
      </details>
    </li>
  );
}

export function LiveClock({ since }: { since: string }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  const start = Date.parse(since);
  return Number.isNaN(start) ? null : duration(now - start);
}

export function PersonMessage({
  comment,
  name,
  receipt,
  attachments,
}: {
  comment: Pick<Comment, "id" | "body" | "created_at" | "edited_at">;
  name: string;
  receipt?: ReactNode;
  attachments: Attachment[];
}) {
  return (
    <article className="flex gap-3" aria-label={name}>
      <span
        aria-hidden
        className="grid size-8 shrink-0 place-items-center rounded-full bg-secondary text-xs font-semibold text-secondary-foreground"
      >
        {name.slice(0, 1).toUpperCase() || "?"}
      </span>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-baseline gap-x-2 text-sm">
          <span className="font-semibold">{name}</span>
          <span className="text-xs text-muted-foreground">
            <Time at={comment.created_at} />
          </span>
          {comment.edited_at && (
            <span className="text-xs text-muted-foreground">
              <Trans>edited</Trans>
            </span>
          )}
        </div>
        {comment.body && (
          <p className="mt-1 w-fit max-w-full rounded-2xl rounded-tl-sm bg-muted px-3.5 py-2 text-sm leading-6 wrap-anywhere whitespace-pre-wrap">
            {comment.body}
          </p>
        )}
        {attachments.length > 0 && <Attachments attachments={attachments} />}
        {receipt}
      </div>
    </article>
  );
}

function Receipt({ comment, source }: { comment: Comment; source?: string }) {
  const { i18n } = useLingui();
  const how =
    comment.delivery === "steer" && source === "interrupt" ? "interrupt" : comment.delivery;
  const Icon = how === "interrupt" ? Zap : how === "queue" ? Clock : CornerDownRight;
  const state = comment.delivery_state;
  const text =
    state === "pending"
      ? msg`No team is assigned to read this`
      : state === "converted"
        ? msg`Read when the next run started`
        : how === "trigger"
          ? msg`Read when the run started`
          : how === "steer"
            ? msg`accepted, read after the current step`
            : how === "interrupt"
              ? msg`accepted, step stopped and read at once`
              : msg`Read when the run ended`;
  return (
    <p
      className="mt-1 flex items-center gap-1.5 text-xs text-muted-foreground"
      data-receipt={state}
    >
      <Icon aria-hidden className="size-3.5" />
      <span>
        {how === "trigger" ? i18n._(text) : `${i18n._(deliveryLabels[how])} · ${i18n._(text)}`}
      </span>
    </p>
  );
}

export function PermissionLine({
  entry,
  names,
}: {
  entry: Extract<Entry, { type: "permission" }>;
  names: Names;
}) {
  const { t } = useLingui();
  const memberId = useContext(ApiSessionContext)?.memberId;
  const asked = entry.tool || t`A tool call`;
  const by =
    entry.decidedBy === "rule"
      ? t`by the rule ${entry.rule || "?"}`
      : entry.decidedBy === "gate"
        ? t`until a person approves it`
        : entry.decidedBy === memberId
          ? t`with your approval`
          : entry.decidedBy
            ? t`with ${names.member(entry.decidedBy)}'s approval`
            : "";
  const agent =
    entry.agentLabel && entry.agentLabel !== "lead"
      ? entry.agentLabel.startsWith("subagent:")
        ? names.agent(entry.agentLabel).name
        : entry.agentLabel
      : entry.agent && !entry.agentLabel && !names.agent(entry.agent).lead
        ? names.agent(entry.agent).name
        : null;
  const Icon = entry.allowed ? ShieldCheck : ShieldX;
  return (
    <p
      className="flex items-start gap-2 px-3 text-xs text-muted-foreground"
      data-permission={entry.allowed ? "allowed" : "denied"}
    >
      <Icon aria-hidden className="mt-px size-3.5 shrink-0" />
      <span className="min-w-0 flex-1 wrap-anywhere">
        {agent && <>{agent}: </>}
        {entry.allowed ? t`${asked} allowed ${by}` : t`${asked} denied ${by}`}
        {entry.target && <code className="ms-1 font-mono wrap-break-word">{entry.target}</code>}
        <span className="ms-2">
          <Time at={entry.at} />
        </span>
      </span>
    </p>
  );
}

/** The run's session is new: what it starts from instead of its memory, and why. */
function NewSessionLine({ entry }: { entry: Extract<Entry, { type: "notice" }> }) {
  return (
    <p data-new-session className="flex items-start gap-2 rounded-md bg-muted/50 px-3 py-2 text-sm">
      <History aria-hidden className="mt-0.5 size-4 shrink-0 text-status-needs-you" />
      <span className="min-w-0 flex-1 wrap-anywhere">
        <Trans>
          The team starts a new session here, because its earlier session could not be resumed on
          this worker. It starts from the issue, its comments, its deliverables and the lead’s last
          messages, not from the whole earlier conversation.
        </Trans>
        <span className="ms-2 text-xs text-muted-foreground">
          <Time at={entry.at} />
        </span>
        {entry.text && (
          <span className="block text-xs text-muted-foreground" data-new-session-reason>
            <Trans>The worker’s reason: {entry.text}</Trans>
          </span>
        )}
      </span>
    </p>
  );
}

function Notice({ entry }: { entry: Extract<Entry, { type: "notice" }> }) {
  if (entry.code === SESSION_RESEEDED) return <NewSessionLine entry={entry} />;
  const Icon =
    entry.level === "error" ? CircleAlert : entry.level === "warning" ? TriangleAlert : Info;
  return (
    <p
      className={`flex items-start gap-2 rounded-md px-3 py-2 text-sm ${entry.level === "error" ? "bg-status-failed/10" : "bg-muted/50"}`}
    >
      <Icon
        aria-hidden
        className={`mt-0.5 size-4 shrink-0 ${entry.level === "error" ? "text-status-failed" : entry.level === "warning" ? "text-status-needs-you" : "text-muted-foreground"}`}
      />
      <span className="min-w-0 flex-1 wrap-anywhere">
        {entry.text || entry.code}
        <span className="ms-2 text-xs text-muted-foreground">
          <Time at={entry.at} />
        </span>
      </span>
    </p>
  );
}

export function Attachments({ attachments }: { attachments: Attachment[] }) {
  return (
    <ul className="mt-2 flex flex-wrap gap-2">
      {attachments.map((attachment) => (
        <li key={attachment.id} className="max-w-full">
          {isInlineImage(attachment.media_type) ? (
            <InlineImage attachment={attachment} />
          ) : (
            <FileChip attachment={attachment} />
          )}
        </li>
      ))}
    </ul>
  );
}

function InlineImage({ attachment }: { attachment: Attachment }) {
  const { t } = useLingui();
  const content = useAttachmentContent(attachment, true);
  if (content.isError) return <FileChip attachment={attachment} />;
  return content.url ? (
    <a
      href={content.url}
      target="_blank"
      rel="noreferrer"
      className="block rounded-lg outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      <img
        src={content.url}
        alt={attachment.filename}
        className="max-h-80 max-w-full rounded-lg border border-border object-contain sm:max-w-sm"
      />
    </a>
  ) : (
    <span
      role="status"
      className="block h-32 w-48 animate-pulse rounded-lg bg-muted motion-reduce:animate-none"
    >
      <span className="sr-only">{t`Loading ${attachment.filename}`}</span>
    </span>
  );
}

function FileChip({ attachment }: { attachment: Attachment }) {
  const { i18n, t } = useLingui();
  const [wanted, setWanted] = useState(false);
  const content = useAttachmentContent(attachment, wanted);
  const link = useRef<HTMLAnchorElement>(null);
  useEffect(() => {
    if (wanted && content.url) {
      link.current?.click();
      setWanted(false);
    }
  }, [wanted, content.url]);
  const size =
    attachment.size < 1024 * 1024
      ? t`${i18n.number(Math.max(1, Math.round(attachment.size / 1024)))} KB`
      : t`${i18n.number(attachment.size / 1024 / 1024, { maximumFractionDigits: 1 })} MB`;
  return (
    <>
      <button
        type="button"
        onClick={() => setWanted(true)}
        className="inline-flex max-w-full items-center gap-2 rounded-md border border-border bg-background px-2.5 py-1.5 text-sm outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring"
      >
        {wanted && content.isFetching ? (
          <LoaderCircle aria-hidden className="size-4 motion-safe:animate-spin" />
        ) : (
          <FileText aria-hidden className="size-4" />
        )}
        <span className="truncate">{attachment.filename}</span>
        <span className="shrink-0 text-xs text-muted-foreground">{size}</span>
      </button>
      {content.url && (
        <a ref={link} href={content.url} download={attachment.filename} hidden>
          {attachment.filename}
        </a>
      )}
    </>
  );
}
