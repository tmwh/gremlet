import { Button, buttonVariants } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { Check } from "lucide-react";
import { useState } from "react";
import { getInstanceUrl } from "../instance-config";
import { useWebAuth } from "../web-auth";
import type { StepId } from "./checklist-model";
import { useChecklist } from "./checklist-queries";
import { useInstanceVersion } from "./version";

export function WelcomePage() {
  const { t } = useLingui();
  const checklist = useChecklist();
  const [copied, setCopied] = useState<"yes" | "no">();
  const auth = useWebAuth();
  const organization =
    auth?.state.kind === "signed-in" ? auth.state.info.organizations[0] : undefined;
  const origin = getInstanceUrl()?.origin ?? "";
  const version = useInstanceVersion();
  const command = `curl -fsSL https://raw.githubusercontent.com/tmwh/gremlet/${version ?? "v0.0.1"}/deploy/install.sh | sh -s -- cli\ngremlet worker pair --server '${origin}'`;
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(command);
      setCopied("yes");
    } catch {
      setCopied("no");
    }
  };
  const texts: Record<
    StepId,
    { title: string; body: string; action: string; to: string; search?: object }
  > = {
    worker: {
      title: t`Pair a worker`,
      body: t`A worker is a machine that runs your agents. Pair this computer or another one with a code.`,
      action: t`Open Workers`,
      to: "/workers",
    },
    harness: {
      title: t`Sign the worker in to a harness`,
      body: t`Sign the worker in to Claude Code, Codex CLI or oh-my-pi, or add an organization API key in Settings.`,
      action: t`Open Workers`,
      to: "/workers",
    },
    repository: {
      title: t`Add a repository`,
      body: t`Create a project and say where its work lives: a repository, or just a folder for documents.`,
      action: t`Open Projects`,
      to: "/projects",
    },
    team: {
      title: t`Create a team`,
      body: t`Teams are hired into a project: a lead and a roster that run on your worker.`,
      action: t`Open Teams`,
      to: "/teams",
    },
    issue: {
      title: t`Assign an issue`,
      body: t`One sentence is enough. A team starts a run on it.`,
      action: t`New issue`,
      to: "/issues",
      search: { dialog: "new-issue" },
    },
  };
  if (!checklist.applies)
    return (
      <section className="mx-auto w-full max-w-3xl px-3 py-8 sm:px-9">
        <p className="text-sm text-muted-foreground">
          <Trans>Owners and admins set this instance up.</Trans>
        </p>
      </section>
    );
  return (
    <section
      aria-labelledby="welcome-title"
      className="mx-auto w-full max-w-3xl space-y-6 px-3 py-6 sm:px-9 sm:py-12"
    >
      <p className="text-sm text-muted-foreground" data-setup-done>
        <Trans>{organization?.name ?? "This instance"} is set up.</Trans>
      </p>
      <header className="space-y-2">
        <h1 id="welcome-title" className="font-display text-4xl tracking-tight sm:text-5xl">
          {checklist.loaded && checklist.complete ? (
            <Trans>That is everything</Trans>
          ) : (
            <Trans>Nobody home yet</Trans>
          )}
        </h1>
        <p className="text-sm text-muted-foreground" data-welcome-lead>
          {checklist.loaded && checklist.complete ? (
            <Trans>Your team is working. You will hear from it when it needs a decision.</Trans>
          ) : (
            <Trans>
              Five steps from an empty instance to teams that work while you do something else.
              About ten minutes.
            </Trans>
          )}
        </p>
      </header>
      {!checklist.loaded ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Checking what is set up…</Trans>
        </p>
      ) : (
        <ol className="divide-y rounded-xl border" data-checklist>
          {checklist.steps.map(({ id, state }, index) => (
            <li
              key={id}
              data-step={id}
              data-step-state={state}
              className={`flex flex-wrap items-start gap-3 px-4 py-4 ${state === "locked" ? "opacity-60" : ""}`}
            >
              <span
                aria-hidden
                className={`mt-0.5 grid size-6 shrink-0 place-items-center rounded-full border text-xs ${state === "done" ? "bg-primary text-primary-foreground" : ""}`}
              >
                {state === "done" ? <Check className="size-4" /> : index + 1}
              </span>
              <div className="min-w-0 flex-1 basis-60">
                <h2 className="font-medium">{texts[id].title}</h2>
                <p className="text-sm text-muted-foreground">{texts[id].body}</p>
                {id === "worker" && state === "current" && (
                  <div className="mt-3 space-y-2" data-install-command>
                    <p className="text-sm">
                      <Trans>On the machine that should run work:</Trans>
                    </p>
                    <pre className="overflow-x-auto rounded-lg border bg-muted/40 p-3 font-mono text-xs">
                      <code>{command}</code>
                    </pre>
                    <div className="flex flex-wrap items-center gap-2">
                      <Button size="sm" variant="outline" onClick={() => void copy()}>
                        <Trans>Copy</Trans>
                      </Button>
                      {copied === "yes" && (
                        <span role="status" className="text-sm text-muted-foreground">
                          <Trans>Copied.</Trans>
                        </span>
                      )}
                      {copied === "no" && (
                        <span role="alert" className="text-sm text-destructive">
                          <Trans>Could not copy the command. Select it and copy it by hand.</Trans>
                        </span>
                      )}
                    </div>
                    <p className="text-sm text-muted-foreground">
                      <Trans>It prints a code. Confirm it in Workers.</Trans>
                    </p>
                    <p className="text-xs text-muted-foreground">
                      <Trans>
                        On a Mac you can install the desktop app instead: it is a worker too.
                      </Trans>
                    </p>
                  </div>
                )}
                <p className="mt-1 text-xs font-medium" data-step-word>
                  {state === "done" ? (
                    <Trans>Done</Trans>
                  ) : state === "current" ? (
                    <Trans>Next</Trans>
                  ) : (
                    <Trans>Later</Trans>
                  )}
                </p>
              </div>
              {state !== "done" && (
                <Link
                  to={texts[id].to}
                  search={texts[id].search as never}
                  className={buttonVariants({
                    size: "sm",
                    variant: state === "current" ? "default" : "outline",
                  })}
                >
                  {texts[id].action}
                </Link>
              )}
            </li>
          ))}
        </ol>
      )}
      {checklist.loaded && checklist.complete && (
        <Link to="/inbox" className={buttonVariants()}>
          <Trans>Go to the inbox</Trans>
        </Link>
      )}
      <p className="text-sm text-muted-foreground">
        <Trans>
          You can also set all of this up by asking: connect any MCP client to this instance and say
          what you want.
        </Trans>
      </p>
    </section>
  );
}
