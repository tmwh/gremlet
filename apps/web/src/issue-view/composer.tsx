import type { components } from "@gremlet/api-client";
import { Button } from "@gremlet/ui/components/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@gremlet/ui/components/dropdown-menu";
import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import {
  ChevronDown,
  Circle,
  CircleX,
  Clock,
  CornerDownRight,
  Diamond,
  FilePlus,
  LoaderCircle,
  Pause,
  Pencil,
  Plus,
  Send,
  X,
  Zap,
} from "lucide-react";
import { useId, useRef, useState } from "react";
import { PauseControls } from "../company/orchestration/controls";
import { type Team, useCompany } from "../company/queries";
import { harnessLabels } from "../company/teams/fields";
import { MovingSentence } from "../relocation/move-entry";
import type { Issue } from "../use-issue-list";
import { ChangeProviderLink } from "../workers/change-provider-link";
import { deliveryLabels, LiveClock, Time } from "./conversation";
import type { Comment } from "./conversation-model";
import { viewKey } from "./queries";
import { defaultDelivery, type RunStatus, toneOf } from "./status";

type Schemas = components["schemas"];
type Delivery = Schemas["CommentDelivery"];

export const maxAttachmentBytes = 10 * 1024 * 1024;

export const blockedSentences = {
  no_worker: msg`No worker can take this team’s runs right now.`,
  worker_offline: msg`The team’s worker is offline. The run starts when it comes back.`,
  account_missing: msg`Nobody is signed in to the team’s harness on its worker.`,
  account_limited: msg`The account that pays for this run has reached its limit.`,
  capacity: msg`Every eligible worker is busy. The run starts when one is free.`,
  disk_pressure: msg`The worker is short on disk space.`,
  workspace_limit: msg`The worker has reached its workspace limit.`,
  checkout_busy: msg`Waiting for the checkout: another issue’s run holds it.`,
  checkout_dirty: msg`The checkout has uncommitted changes.`,
  checkout_unfinished: msg`The checkout has an unfinished git operation.`,
  harness_missing: msg`No worker offers the team’s harness. The run starts when one does.`,
  host_runtime_shared: msg`The team’s worker is shared, and a shared worker runs attempts only in containers, which this one cannot run. Pair your own computer as a personal worker in Workers → Add worker → This computer, or run this worker on Linux with Docker.`,
  container_runtime_missing: msg`No shared worker runs attempts in containers. Pair your own computer as a personal worker in Workers → Add worker → This computer, or add a Linux worker with Docker.`,
  container_login_unsupported: msg`oh-my-pi cannot use the worker’s login in a container. Add an organization key for oh-my-pi, or run the team on a personal worker without a container.`,
  provider_key_missing: msg`The organization has no key for the provider of the lead’s model. Add an organization key for that provider, or sign the worker in.`,
  provider_login_only: msg`This model’s provider works only with a worker’s login. Give the lead a model of a provider that takes a key, or run on a worker whose login can be used.`,
  login_provider_mismatch: msg`A model of this team is of another provider than the worker’s oh-my-pi login. Choose that provider’s login on the worker, or change the team’s models.`,
  backoff: msg`The last attempt failed to start; the run tries again after a short wait.`,
  model_denied: msg`The model this run would use is one the organization denies. An owner or admin lifts the denial in Settings, or the team or the issue names another model.`,
} satisfies Record<Schemas["RunBlockedReason"], ReturnType<typeof msg>>;

const holdWords = {
  paused: msg`Paused`,
  stopped: msg`Stopped`,
  budget: msg`Held by a budget`,
  no_progress: msg`Held: no progress`,
  moving: msg`Held: moving to another worker`,
} satisfies Record<Schemas["HoldReason"], ReturnType<typeof msg>>;

const holdScopes = {
  organization: msg`The organization is held.`,
  project: msg`The project is held.`,
  team: msg`The team is held.`,
  issue: msg`This issue is held.`,
  budget: msg`A budget holds this work.`,
} satisfies Record<Schemas["HoldScope"], ReturnType<typeof msg>>;

const waitPhrases = {
  timer: msg`a timer`,
  issue: msg`another issue`,
  ask: msg`an answer`,
  approval: msg`an approval`,
  deliverable: msg`a review`,
  command: msg`a background command`,
} satisfies Record<Schemas["WaitKind"], ReturnType<typeof msg>>;

const toneIcons = {
  working: LoaderCircle,
  needs: Diamond,
  waiting: Clock,
  paused: Pause,
  failed: CircleX,
  idle: Circle,
};

const toneColors = {
  working: "text-status-working",
  needs: "text-status-needs-you",
  waiting: "text-status-waiting",
  paused: "text-status-idle",
  failed: "text-status-failed",
  idle: "text-status-idle",
};

/** Where a member takes the one action the platform names for a cause it cannot clear by itself. */
const causeActions: Record<
  string,
  { label: MessageDescriptor; to: string; search?: { tab: "settings" } }
> = {
  "hold.release": { label: msg`Resume it`, to: "/teams/$teamId" },
  "relocation.start": {
    label: msg`Move the team`,
    to: "/teams/$teamId",
    search: { tab: "settings" },
  },
  "worker_pairing.confirm": { label: msg`Open Workers`, to: "/workers" },
  "worker_login.sign_in": { label: msg`Open Workers`, to: "/workers" },
  "worker_login.choose": { label: msg`Choose the worker's login`, to: "/workers" },
  "organization_key.set": { label: msg`Set the organization's key`, to: "/settings/api-keys" },
  "budget.set": { label: msg`Raise the budget`, to: "/usage" },
};

export function StatusLine({
  status,
  issue,
  run,
  agentName,
  cause,
  onShow,
  onTakeOver,
}: {
  status: RunStatus;
  issue: Issue;
  run?: Schemas["Run"] | null;
  agentName: (id: string | null) => string;
  /** Why the team cannot start this issue now, and what clears it, as the platform says. */
  cause?: Schemas["CannotRun"] | null;
  onShow?: () => void;
  /** Becomes responsible, which frees a held issue: the one action the platform names. */
  onTakeOver?: () => void;
}) {
  const { i18n, t } = useLingui();
  const tone = toneOf(status);
  const Icon = toneIcons[tone];
  let word = "";
  let sentence: React.ReactNode = null;
  switch (status.kind) {
    case "working": {
      word = t`Working`;
      const who = status.activity ? agentName(status.activity.agent) : "";
      const step = status.activity?.step;
      sentence = (
        <>
          <span className="tabular-nums">
            <LiveClock since={status.since} />
          </span>
          {status.activity && (
            <>
              {" · "}
              {status.activity.writing ? (
                <Trans>{who} is writing</Trans>
              ) : step?.kind === "reasoning" ? (
                <Trans>{who} is thinking</Trans>
              ) : step ? (
                <Trans>
                  {who} is running{" "}
                  <code className="font-mono text-xs">{step.target || step.name}</code>
                </Trans>
              ) : null}
            </>
          )}
        </>
      );
      break;
    }
    case "ending":
      word = t`Ending`;
      sentence = t`The run is finishing its last step.`;
      break;
    case "offline": {
      word = t`Worker offline`;
      const worker = status.worker;
      sentence = status.since ? (
        <Trans>
          {worker} has not answered since <Time at={status.since} />. The run continues if it comes
          back.
        </Trans>
      ) : (
        <Trans>{worker} is not connected. The run continues if it comes back.</Trans>
      );
      break;
    }
    case "queued": {
      word = t`Queued`;
      const { reason, provider } = status;
      sentence =
        reason === "provider_key_missing" && provider
          ? t`The organization has no ${provider} key for the lead’s model. Add one in Settings → API keys, or sign the worker in.`
          : reason === "provider_login_only" && provider
            ? t`The lead’s model is on ${provider}, which works only with a worker’s login. Give the lead a model of a provider that takes a key, or run on a worker whose login can be used.`
            : reason
              ? i18n._(blockedSentences[reason])
              : t`The team starts on it shortly.`;
      break;
    }
    case "refused": {
      word = t`Refused`;
      const { worker, reason } = status;
      sentence = t`${worker} refused the run: ${reason}`;
      break;
    }
    case "held":
      word = status.hold.reason === "moving" ? t`Moving` : i18n._(holdWords[status.hold.reason]);
      sentence =
        status.hold.reason === "moving" ? (
          <MovingSentence issue={issue} />
        ) : (
          <>
            {i18n._(holdScopes[status.hold.scope_type])}{" "}
            <Trans>Nothing runs until someone resumes it.</Trans>
            {status.hold.note && <> · {status.hold.note}</>}
          </>
        );
      break;
    case "stopped":
      word = t`Run stopped`;
      sentence = status.held ? t`Held until someone resumes the issue.` : status.detail;
      break;
    case "waiting": {
      word = t`Waiting`;
      const parts = status.waits.map((wait) =>
        wait.kind === "timer" && wait.due_at
          ? t`a timer until ${i18n.date(new Date(wait.due_at), { timeStyle: "short" })}`
          : i18n._(waitPhrases[wait.kind]),
      );
      const list = new Intl.ListFormat(i18n.locale).format(parts);
      sentence = (
        <>
          {parts.length > 0 && <Trans>Waiting on {list}.</Trans>}
          {status.note && <> {status.note}</>}
        </>
      );
      break;
    }
    case "needs":
      word = t`Needs you`;
      sentence = status.note;
      break;
    case "failed":
      word = t`Failed`;
      sentence = [status.detail, status.note].filter(Boolean).join(" · ");
      break;
    case "none":
      break;
  }
  const shown = cause && cause.cause !== "busy" ? cause : null;
  if (shown && (status.kind === "none" || status.kind === "queued")) {
    word = shown.cause === "responsible_deactivated" ? t`Held: no responsible member` : t`Waiting`;
    sentence = shown.text;
  }
  const held = shown?.cause === "responsible_deactivated";
  const action = shown?.may_act ? causeActions[shown.action ?? ""] : undefined;
  const active = run && run.state !== "ended" && run.state !== "ending" && !run.stop_reason;
  return (
    <section
      aria-label={t`Run controls`}
      className="flex flex-wrap items-start justify-between gap-x-3 gap-y-2 border-b border-border px-3 py-2 sm:px-5"
    >
      <p
        role="status"
        className="flex min-w-0 flex-1 basis-56 items-start gap-2 text-sm"
        data-status={status.kind}
        data-cannot-run={shown?.cause}
      >
        {status.kind === "none" && !shown ? (
          <span className="text-muted-foreground">
            {issue.assignee_team_id
              ? t`Nothing is running on this issue.`
              : t`No team is assigned to this issue.`}
          </span>
        ) : (
          <>
            <Icon
              aria-hidden
              className={`mt-0.5 size-4 shrink-0 ${toneColors[tone]} ${tone === "working" ? "motion-safe:animate-spin" : ""} ${tone === "needs" ? "fill-current" : ""}`}
            />
            <span className="min-w-0">
              <span className="font-medium">{word}</span>
              {sentence && <span className="text-muted-foreground"> · {sentence}</span>}
              {status.kind === "queued" && status.reason === "login_provider_mismatch" && (
                <>
                  {" "}
                  <ChangeProviderLink teamId={issue.assignee_team_id} />
                </>
              )}
              {held && shown?.may_act && onTakeOver && (
                <>
                  {" "}
                  <Button
                    variant="outline"
                    size="sm"
                    className="max-sm:min-h-11"
                    data-cause-action="take-over"
                    onClick={onTakeOver}
                  >
                    <Trans>Take over this issue</Trans>
                  </Button>
                </>
              )}
              {action && (
                <>
                  {" "}
                  <Link
                    to={action.to}
                    params={{ teamId: issue.assignee_team_id ?? "" }}
                    search={action.search}
                    className="font-medium text-link underline-offset-4 hover:underline"
                    data-cause-action={shown?.action}
                  >
                    {i18n._(action.label)}
                  </Link>
                </>
              )}
              {shown?.until && (
                <span className="text-muted-foreground" data-cause-until={shown.until}>
                  {" "}
                  {t`Back at ${i18n.date(new Date(shown.until), { timeStyle: "short" })}.`}
                </span>
              )}
              {shown && status.kind !== "none" && status.kind !== "queued" && (
                <span className="text-muted-foreground" data-cause-text={shown.cause}>
                  {" "}
                  {shown.text}
                </span>
              )}
              {shown && !shown.may_act && shown.actors && (
                <span className="text-muted-foreground" data-cause-actors={shown.actors}>
                  {" "}
                  {t`${shown.actors} can clear it.`}
                </span>
              )}
            </span>
          </>
        )}
      </p>
      {status.kind === "needs" && onShow && (
        <Button variant="outline" size="sm" onClick={onShow}>
          <Trans>Show</Trans>
        </Button>
      )}
      {!issue.archived_at && !issue.closed_at && (
        <PauseControls kind="issue" id={issue.id} name={issue.key} run={active ? run : undefined} />
      )}
    </section>
  );
}

function tooLate(response: Response) {
  return response.status === 409;
}

export function PendingStrip({
  comments,
  memberId,
  memberName,
  leadName,
  canSendNow,
  onEdit,
  onNotice,
}: {
  comments: Comment[];
  memberId: string;
  memberName: (id?: string | null) => string;
  leadName: string;
  canSendNow: boolean;
  onEdit: (comment: Comment) => void;
  onNotice: (text: string) => void;
}) {
  const { i18n, t } = useLingui();
  const company = useCompany();
  const cache = useQueryClient();
  const [busy, setBusy] = useState<string>();
  if (comments.length === 0) return null;

  async function act(comment: Comment, action: "cancel" | "now") {
    if (busy) return;
    setBusy(comment.id);
    try {
      const { client, header } = company.request();
      const response =
        action === "cancel"
          ? await client.POST("/v1/comments/{comment_id}/cancel", {
              params: { header, path: { comment_id: comment.id } },
              body: {},
            })
          : await client.POST("/v1/comments/{comment_id}/update", {
              params: { header, path: { comment_id: comment.id } },
              body: { delivery: "interrupt" },
            });
      if (tooLate(response.response)) onNotice(t`Too late: ${leadName} has already read this.`);
      else if (!response.response.ok) onNotice(t`Could not change the message. Try again.`);
      else if (action === "cancel") onNotice(t`Message canceled. ${leadName} never saw it.`);
    } catch {
      onNotice(t`Could not change the message. Try again.`);
    } finally {
      setBusy(undefined);
      void cache.invalidateQueries({ queryKey: viewKey(company, comments[0]?.issue_id ?? "") });
    }
  }

  return (
    <ul
      aria-label={t`Messages not delivered yet`}
      className="divide-y divide-border border-b border-border"
    >
      {comments.map((comment) => {
        const own = comment.author_member_id === memberId;
        const Icon =
          comment.delivery === "interrupt"
            ? Zap
            : comment.delivery === "queue"
              ? Clock
              : CornerDownRight;
        const how =
          comment.delivery === "queue"
            ? t`Queued · read when this run ends`
            : comment.delivery === "interrupt"
              ? t`Interrupt · stopping the step`
              : comment.delivery === "steer"
                ? t`Steer · read after the current step`
                : t`Starts a run`;
        const state =
          comment.delivery_state === "delivered" ? t`Delivered to the worker` : t`Pending`;
        return (
          <li
            key={comment.id}
            className="flex flex-wrap items-center gap-x-2 gap-y-1 px-3 py-1.5 text-sm sm:px-5"
            data-delivery-state={comment.delivery_state}
          >
            <Icon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
            <span className="min-w-0 flex-1 truncate" title={comment.body}>
              {!own && (
                <span className="font-medium">{memberName(comment.author_member_id)}: </span>
              )}
              {comment.body}
            </span>
            <span className="text-xs whitespace-nowrap text-muted-foreground">
              {how} · {state}
            </span>
            {own && (
              <span className="flex gap-1">
                {canSendNow &&
                  comment.delivery !== "interrupt" &&
                  comment.delivery !== "trigger" && (
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={busy === comment.id}
                      onClick={() => void act(comment, "now")}
                    >
                      <Trans>Send now</Trans>
                    </Button>
                  )}
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={busy === comment.id}
                  onClick={() => onEdit(comment)}
                >
                  <Pencil aria-hidden />
                  <Trans>Edit</Trans>
                </Button>
                <Button
                  size="icon-sm"
                  variant="ghost"
                  aria-label={t`Cancel this message`}
                  title={t`Cancel this message`}
                  disabled={busy === comment.id}
                  onClick={() => void act(comment, "cancel")}
                >
                  <X aria-hidden />
                </Button>
              </span>
            )}
            <span className="sr-only">{i18n._(deliveryLabels[comment.delivery])}</span>
          </li>
        );
      })}
    </ul>
  );
}

function readFile(file: File) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ""));
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

export function Composer({
  issue,
  team,
  status,
  leadName,
  workerName,
  editing,
  draftSeed,
  onEditDone,
  notice,
  onNotice,
}: {
  issue: Issue;
  team?: Team;
  status: RunStatus;
  leadName: string;
  workerName?: string;
  editing?: Comment;
  draftSeed: { text: string; version: number };
  onEditDone: () => void;
  notice?: string;
  onNotice: (text?: string) => void;
}) {
  const { i18n, t } = useLingui();
  const company = useCompany();
  const cache = useQueryClient();
  const navigate = useNavigate();
  const id = useId();
  const fileInput = useRef<HTMLInputElement>(null);
  const [text, setText] = useState(draftSeed.text);
  const [seed, setSeed] = useState(draftSeed.version);
  const [files, setFiles] = useState<File[]>([]);
  const [override, setOverride] = useState<Delivery>();
  const [sending, setSending] = useState(false);
  const [failed, setFailed] = useState<string>();
  const sendingRef = useRef(false);
  const attempt = useRef<{
    signature: string;
    key: string;
    uploaded: Set<number>;
    commentId?: string;
  }>(undefined);
  // A message filed as a new issue carries one client key for as long as it is unchanged, so
  // sending it again after a lost answer returns the first issue instead of a second one.
  const filing = useRef<{ signature: string; key: string; uploaded: Set<number> }>(undefined);
  if (seed !== draftSeed.version) {
    setSeed(draftSeed.version);
    setText(draftSeed.text);
  }

  const working = status.kind === "working" || status.kind === "offline";
  const delivery = working ? (override ?? defaultDelivery(status)) : "trigger";
  const teamName = team?.name ?? "";
  const key = issue.key;
  const worker = workerName ?? "";
  const label = editing
    ? t`Save edit`
    : delivery === "steer"
      ? t`Steer`
      : delivery === "interrupt"
        ? t`Interrupt`
        : delivery === "queue"
          ? t`Queue`
          : t`Send`;
  const hint = editing
    ? t`Editing a message ${leadName} has not read yet.`
    : !issue.assignee_team_id
      ? t`No team is assigned. People on this issue see your message.`
      : status.kind === "offline"
        ? t`${worker} is offline. ${leadName} reads this when it comes back.`
        : delivery === "steer"
          ? t`${leadName} reads this after the current step. ⌘⇧⏎ interrupts instead.`
          : delivery === "interrupt"
            ? t`Stops the current step now, then ${leadName} reads this.`
            : delivery === "queue"
              ? t`${leadName} reads this when this run ends.`
              : status.kind === "queued" || status.kind === "refused"
                ? t`The run has not started yet. ${leadName} reads this when it does.`
                : status.kind === "held" || status.kind === "stopped"
                  ? t`${leadName} reads this when someone resumes the work.`
                  : status.kind === "ending"
                    ? t`The run is ending. This starts the next run.`
                    : t`Starts a run on this issue.`;
  const placeholder = !issue.assignee_team_id
    ? t`Write a comment on ${key}`
    : working
      ? t`Steer ${teamName} on ${key}`
      : t`Message ${teamName} about ${key}`;

  async function upload(target: { commentId?: string; issueId: string }) {
    const state = attempt.current;
    const { client, header } = company.request();
    for (const [index, file] of files.entries()) {
      if (state?.uploaded.has(index)) continue;
      const response = await client.POST("/v1/issues/{issue}/attachments", {
        params: { header, path: { issue: target.issueId } },
        body: {
          comment_id: target.commentId,
          filename: file.name,
          media_type: file.type || "application/octet-stream",
          content_base64: await readFile(file),
        },
      });
      if (!response.response.ok) throw new Error(`Attachment failed (${response.response.status})`);
      state?.uploaded.add(index);
    }
  }

  function finish() {
    attempt.current = undefined;
    setText("");
    setFiles([]);
    setOverride(undefined);
    setFailed(undefined);
    void cache.invalidateQueries({ queryKey: viewKey(company, issue.id) });
  }

  async function submit(chosen: Delivery = delivery) {
    const body = text.trim() || files.map((file) => file.name).join(", ");
    if (!body || sendingRef.current) return;
    sendingRef.current = true;
    setSending(true);
    setFailed(undefined);
    onNotice(undefined);
    try {
      const { client, header } = company.request();
      if (editing) {
        const response = await client.POST("/v1/comments/{comment_id}/update", {
          params: { header, path: { comment_id: editing.id } },
          body: { body },
        });
        if (tooLate(response.response)) {
          onNotice(
            t`Too late: ${leadName} has already read this. Your text is still in the box; send it as a new message.`,
          );
          onEditDone();
          return;
        }
        if (!response.response.ok) throw new Error(String(response.response.status));
        onEditDone();
        finish();
        return;
      }
      const signature = JSON.stringify([body, chosen, files.map((file) => [file.name, file.size])]);
      if (attempt.current?.signature !== signature) {
        attempt.current = { signature, key: crypto.randomUUID(), uploaded: new Set() };
      }
      const current = attempt.current;
      if (!current.commentId) {
        const response = await client.POST("/v1/issues/{issue}/comments", {
          params: { header, path: { issue: issue.id } },
          body: { body, delivery: chosen, client_key: current.key },
        });
        if (!response.response.ok || !response.data)
          throw new Error(String(response.response.status));
        current.commentId = response.data.comment.id;
      }
      await upload({ commentId: current.commentId, issueId: issue.id });
      finish();
    } catch {
      setFailed(t`Not sent. Nothing was lost: your message is still here.`);
    } finally {
      sendingRef.current = false;
      setSending(false);
    }
  }

  async function newIssue() {
    const body = text.trim();
    if (!body || !issue.assignee_team_id || sendingRef.current) return;
    sendingRef.current = true;
    setSending(true);
    try {
      const signature = JSON.stringify([body, files.map((file) => [file.name, file.size])]);
      if (filing.current?.signature !== signature) {
        filing.current = { signature, key: crypto.randomUUID(), uploaded: new Set() };
      }
      const filed = filing.current;
      const { client, header } = company.request();
      const response = await client.POST("/v1/issues", {
        params: { header },
        body: {
          title: (body.split("\n")[0] ?? body).slice(0, 120),
          description: body,
          assignee_team_id: issue.assignee_team_id,
          project_id: issue.project_id,
          client_key: filed.key,
        },
      });
      if (!response.response.ok || !response.data)
        throw new Error(String(response.response.status));
      attempt.current = { signature: "", key: "", uploaded: filed.uploaded };
      await upload({ issueId: response.data.id });
      filing.current = undefined;
      finish();
      void navigate({ to: "/issues", search: { issue: response.data.key } });
    } catch {
      setFailed(t`Could not open a new issue. Your message is still here.`);
    } finally {
      sendingRef.current = false;
      setSending(false);
    }
  }

  const sendIcon =
    delivery === "interrupt" ? (
      <Zap aria-hidden />
    ) : delivery === "queue" ? (
      <Clock aria-hidden />
    ) : (
      <Send aria-hidden />
    );
  return (
    <form
      className="space-y-2 px-3 py-3 sm:px-5"
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      {(notice || failed) && (
        <p
          role={failed ? "alert" : "status"}
          className="flex items-start justify-between gap-2 rounded-md bg-muted px-3 py-2 text-sm"
        >
          <span>{failed ?? notice}</span>
          {failed ? (
            <Button type="submit" size="sm" variant="outline" disabled={sending}>
              <Trans>Retry</Trans>
            </Button>
          ) : (
            <Button
              type="button"
              size="icon-sm"
              variant="ghost"
              aria-label={t`Dismiss`}
              onClick={() => onNotice(undefined)}
            >
              <X aria-hidden />
            </Button>
          )}
        </p>
      )}
      <div className="rounded-xl border border-input bg-background focus-within:ring-2 focus-within:ring-ring">
        <label htmlFor={`${id}-message`} className="sr-only">
          <Trans>Message</Trans>
        </label>
        <textarea
          id={`${id}-message`}
          rows={2}
          value={text}
          placeholder={placeholder}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing || event.altKey) return;
            if (event.shiftKey && (event.metaKey || event.ctrlKey)) {
              event.preventDefault();
              if (working && !editing) void submit("interrupt");
            } else if (!event.shiftKey) {
              event.preventDefault();
              void submit();
            }
          }}
          className="block max-h-60 min-h-16 w-full resize-y bg-transparent px-3 py-2 text-sm outline-none placeholder:text-muted-foreground max-[760px]:text-base"
        />
        {files.length > 0 && (
          <ul aria-label={t`Files to attach`} className="flex flex-wrap gap-1.5 px-3 pb-2">
            {files.map((file, index) => (
              <li
                key={`${file.name}-${file.size}-${file.lastModified}`}
                className="inline-flex max-w-full items-center gap-1 rounded-md bg-muted px-2 py-0.5 text-xs"
              >
                <FilePlus aria-hidden className="size-3" />
                <span className="truncate">{file.name}</span>
                <button
                  type="button"
                  aria-label={t`Remove ${file.name}`}
                  className="rounded outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  onClick={() => setFiles((list) => list.filter((_, at) => at !== index))}
                >
                  <X aria-hidden className="size-3" />
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className="flex items-center gap-2 border-t border-border px-2 py-1.5">
          <input
            ref={fileInput}
            type="file"
            multiple
            hidden
            aria-label={t`Attach files`}
            onChange={(event) => {
              const chosen = [...(event.target.files ?? [])];
              const tooBig = chosen.filter((file) => file.size > maxAttachmentBytes);
              if (tooBig.length)
                onNotice(
                  t`Files over 10 MB can’t be attached: ${tooBig.map((file) => file.name).join(", ")}`,
                );
              setFiles((list) => [
                ...list,
                ...chosen.filter((file) => file.size <= maxAttachmentBytes),
              ]);
              event.target.value = "";
            }}
          />
          <Button
            type="button"
            size="icon-sm"
            variant="ghost"
            aria-label={t`Attach a file`}
            title={t`Attach a file`}
            disabled={Boolean(editing)}
            onClick={() => fileInput.current?.click()}
          >
            <FilePlus aria-hidden />
          </Button>
          <div className="flex min-w-0 flex-1 items-center gap-1.5 overflow-hidden">
            {team && (
              <span className="inline-flex max-w-40 items-center truncate rounded-full border border-border px-2 py-0.5 text-xs">
                {team.name}
              </span>
            )}
            {team && (
              <span className="hidden max-w-48 truncate rounded-full border border-border px-2 py-0.5 text-xs text-muted-foreground sm:inline-flex">
                {i18n._(harnessLabels[team.harness])}
                {team.agents[0]?.model ? ` · ${team.agents[0].model}` : ""}
              </span>
            )}
            {workerName && (
              <span className="hidden max-w-40 items-center gap-1 truncate rounded-full border border-border px-2 py-0.5 text-xs text-muted-foreground sm:inline-flex">
                <span
                  aria-hidden
                  className={`size-1.5 rounded-full ${status.kind === "offline" ? "bg-status-idle" : "bg-status-done"}`}
                />
                {workerName}
              </span>
            )}
          </div>
          {editing && (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => {
                onEditDone();
                setText("");
              }}
            >
              <Trans>Cancel edit</Trans>
            </Button>
          )}
          <span className="flex">
            <Button
              type="submit"
              size="sm"
              disabled={sending || (!text.trim() && files.length === 0)}
              className={
                working && !editing && issue.assignee_team_id ? "rounded-e-none" : undefined
              }
            >
              {sending ? (
                <LoaderCircle aria-hidden className="motion-safe:animate-spin" />
              ) : (
                sendIcon
              )}
              {label}
            </Button>
            {!editing && issue.assignee_team_id && (working || team) && (
              <DropdownMenu>
                <DropdownMenuTrigger
                  render={
                    <Button
                      type="button"
                      size="sm"
                      aria-label={t`How this message is delivered`}
                      className={
                        working
                          ? "rounded-s-none border-s border-primary-foreground/25 px-1.5"
                          : "ms-1 px-1.5"
                      }
                      variant={working ? "default" : "outline"}
                    />
                  }
                >
                  <ChevronDown aria-hidden />
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="min-w-64">
                  {working && (
                    <>
                      <DeliveryItem
                        icon={<CornerDownRight aria-hidden />}
                        label={t`Steer`}
                        sub={t`Read after the current step`}
                        onClick={() => setOverride("steer")}
                      />
                      <DeliveryItem
                        icon={<Zap aria-hidden />}
                        label={t`Interrupt`}
                        sub={t`Stop the current step now`}
                        onClick={() => setOverride("interrupt")}
                      />
                      <DeliveryItem
                        icon={<Clock aria-hidden />}
                        label={t`Queue`}
                        sub={t`Read when this run ends`}
                        onClick={() => setOverride("queue")}
                      />
                      <DropdownMenuSeparator />
                    </>
                  )}
                  <DeliveryItem
                    icon={<Plus aria-hidden />}
                    label={t`New issue for ${teamName}`}
                    sub={t`Goes to its queue instead of this issue`}
                    disabled={!text.trim()}
                    onClick={() => void newIssue()}
                  />
                </DropdownMenuContent>
              </DropdownMenu>
            )}
          </span>
        </div>
      </div>
      <p className="hidden text-xs text-muted-foreground sm:block">{hint}</p>
    </form>
  );
}

function DeliveryItem({
  icon,
  label,
  sub,
  disabled,
  onClick,
}: {
  icon: React.ReactNode;
  label: string;
  sub: string;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <DropdownMenuItem disabled={disabled} onClick={onClick} className="items-start">
      {icon}
      <span className="grid">
        <span>{label}</span>
        <span className="text-xs text-muted-foreground">{sub}</span>
      </span>
    </DropdownMenuItem>
  );
}
