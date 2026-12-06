import { Button } from "@gremlet/ui/components/button";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { useNavigate } from "@tanstack/react-router";
import { LoaderCircle, Plus } from "lucide-react";
import { useId, useRef, useState } from "react";
import { IssueView } from "../../issue-view/issue-view";
import { useIssue } from "../../use-issue-list";
import { result, type Team, useCompany } from "../queries";
import { Gremlin } from "./gremlin";
import { type QueueIssue, useTeamQueue } from "./team-queue-queries";

export function TeamChat({ team }: { team: Team }) {
  const { t } = useLingui();
  const id = useId();
  const queue = useTeamQueue(team.id);
  const [chosen, setChosen] = useState<string>();
  const data = queue.isError ? undefined : queue.data;
  const [lastNow, setLastNow] = useState<string>();
  const nowKey = data?.now?.issue.key;
  if (nowKey && nowKey !== lastNow) setLastNow(nowKey);
  const current = chosen ?? nowKey ?? lastNow;
  const lead = team.agents.find((agent) => agent.kind === "lead");

  const sections: { label: string; issues: QueueIssue[]; numbered?: boolean }[] = data
    ? [
        { label: t`Now`, issues: data.now ? [data.now.issue] : [] },
        { label: t`Up next`, issues: data.entries.map((entry) => entry.issue), numbered: true },
        { label: t`Waiting`, issues: data.waiting.map((row) => row.issue) },
      ]
    : [];

  return (
    <div className="grid min-w-0 gap-4 lg:grid-cols-[16rem_minmax(0,1fr)]">
      <nav aria-label={t`${team.name} issues`} className="min-w-0">
        <details className="rounded-lg border border-border lg:open:border-transparent" open>
          <summary className="cursor-pointer px-3 py-2 text-sm font-medium lg:hidden">
            <Trans>Issues of this team</Trans>
          </summary>
          <div className="grid gap-4 p-3 lg:p-0">
            <Button
              variant={current ? "outline" : "secondary"}
              size="sm"
              className="justify-start"
              onClick={() => setChosen("")}
            >
              <Plus aria-hidden />
              <Trans>New issue</Trans>
            </Button>
            {queue.isError ? (
              <p role="alert" className="text-sm text-muted-foreground">
                <Trans>Couldn’t load the team’s issues.</Trans>{" "}
                <Button variant="link" size="sm" onClick={() => void queue.refetch()}>
                  <Trans>Try again</Trans>
                </Button>
              </p>
            ) : !data ? (
              <Skeleton className="h-24 w-full" />
            ) : sections.every((section) => section.issues.length === 0) ? (
              <p className="px-2 text-sm text-muted-foreground">
                <Trans>No open issues for this team.</Trans>
              </p>
            ) : (
              sections.map((section, index) =>
                section.issues.length ? (
                  <section
                    key={section.label}
                    aria-labelledby={`${id}-${index}`}
                    className="grid gap-1"
                  >
                    <h3
                      id={`${id}-${index}`}
                      className="text-xs font-semibold text-muted-foreground uppercase"
                    >
                      {section.label}
                    </h3>
                    <ol className="grid gap-0.5">
                      {section.issues.map((issue, position) => (
                        <li key={issue.id}>
                          <button
                            type="button"
                            aria-current={current === issue.key || undefined}
                            onClick={() => setChosen(issue.key)}
                            className="flex w-full items-baseline gap-2 rounded-md px-2 py-1.5 text-start text-sm outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring aria-[current]:bg-accent"
                          >
                            {section.numbered && (
                              <span className="text-xs text-muted-foreground tabular-nums">
                                {position + 1}.
                              </span>
                            )}
                            <span className="font-mono text-xs text-muted-foreground">
                              {issue.key}
                            </span>
                            <span className="min-w-0 truncate">{issue.title}</span>
                          </button>
                        </li>
                      ))}
                    </ol>
                  </section>
                ) : null,
              )
            )}
          </div>
        </details>
      </nav>
      <div className="min-w-0">
        {current ? (
          <ChatIssue key={current} reference={current} />
        ) : (
          <NewIssueChat
            team={team}
            leadName={lead?.name}
            leadSeed={lead?.avatar_seed ?? team.id}
            busy={Boolean(data?.now)}
          />
        )}
      </div>
    </div>
  );
}

function ChatIssue({ reference }: { reference: string }) {
  const issue = useIssue(reference);
  if (issue.data) return <IssueView issue={issue.data} embedded />;
  if (issue.isError || issue.data === null)
    return (
      <p role="alert" className="rounded-lg border p-4 text-sm">
        <Trans>Couldn’t load this issue.</Trans>
      </p>
    );
  return <Skeleton className="h-64 w-full" />;
}

function NewIssueChat({
  team,
  leadName,
  leadSeed,
  busy,
}: {
  team: Team;
  leadName?: string;
  leadSeed: string;
  busy: boolean;
}) {
  const { t } = useLingui();
  const company = useCompany();
  const navigate = useNavigate();
  const id = useId();
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const [failed, setFailed] = useState(false);
  const sendingRef = useRef(false);
  // The key of the message being sent: the same for as long as its text is, so that sending it
  // again after a lost answer names the first send and opens no second issue.
  const attempt = useRef({ text: "", key: "" });
  const name = team.name;
  const lead = leadName ?? name;

  async function send() {
    const body = text.trim();
    if (!body || sendingRef.current) return;
    sendingRef.current = true;
    setSending(true);
    setFailed(false);
    if (attempt.current.text !== body) attempt.current = { text: body, key: crypto.randomUUID() };
    try {
      const { client, header } = company.request();
      const issue = result(
        await client.POST("/v1/issues", {
          params: { header },
          body: {
            title: (body.split("\n")[0] ?? body).slice(0, 120),
            description: body,
            assignee_team_id: team.id,
            project_id: team.project_id,
            client_key: attempt.current.key,
          },
        }),
      );
      attempt.current = { text: "", key: "" };
      void navigate({ to: "/issues", search: { issue: issue.key } });
    } catch {
      setFailed(true);
    } finally {
      sendingRef.current = false;
      setSending(false);
    }
  }

  return (
    <section aria-label={t`Chat with ${name}`} className="rounded-xl border border-border bg-card">
      <div className="grid justify-items-center gap-2 px-5 py-10 text-center">
        <Gremlin seed={leadSeed} size="large" />
        <h2 className="font-medium">
          {busy ? (
            <Trans>{lead} is working on another issue</Trans>
          ) : (
            <Trans>{lead} has nothing on its desk</Trans>
          )}
        </h2>
        <p className="max-w-md text-sm text-muted-foreground">
          {busy ? (
            <Trans>What you write here becomes a new issue and waits in the team’s queue.</Trans>
          ) : (
            <Trans>
              Say what you need. Your first message becomes a new issue and {lead} starts on it.
            </Trans>
          )}
        </p>
      </div>
      <form
        className="space-y-2 border-t border-border px-3 py-3 sm:px-5"
        onSubmit={(event) => {
          event.preventDefault();
          void send();
        }}
      >
        {failed && (
          <p role="alert" className="rounded-md bg-muted px-3 py-2 text-sm">
            <Trans>Could not open the issue. Your message is still here.</Trans>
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
            placeholder={t`Give ${name} something to do`}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
                event.preventDefault();
                void send();
              }
            }}
            className="block max-h-60 min-h-16 w-full resize-y bg-transparent px-3 py-2 text-sm outline-none placeholder:text-muted-foreground"
          />
          <div className="flex items-center justify-end gap-2 border-t border-border px-2 py-1.5">
            <Button type="submit" size="sm" disabled={sending || !text.trim()}>
              {sending ? (
                <LoaderCircle aria-hidden className="motion-safe:animate-spin" />
              ) : (
                <Plus aria-hidden />
              )}
              <Trans>New issue</Trans>
            </Button>
          </div>
        </div>
        <p className="hidden text-xs text-muted-foreground sm:block">
          <Trans>Opens a new issue for {name}. The title is written from your first line.</Trans>
        </p>
      </form>
    </section>
  );
}
