import { Button } from "@gremlet/ui/components/button";
import { Input } from "@gremlet/ui/components/input";
import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";
import type { Team } from "../company/queries";
import type { Issue } from "../use-issue-list";

/// The model and effort this issue runs on (AGT-6): its own where it sets them, the team lead's
/// otherwise. One issue changes and the rest of the team does not.
export function RunModel({
  issue,
  team,
  onSave,
}: {
  issue: Issue;
  team?: Team;
  /// Saves this issue's model and effort, or clears them with null, and returns the platform's
  /// refusal when it has one.
  onSave: (model: string | null, effort: string | null) => Promise<string | undefined>;
}) {
  const { t } = useLingui();
  const lead = team?.agents?.find((agent) => agent.kind === "lead");
  const [editing, setEditing] = useState(false);
  const [model, setModel] = useState(issue.model ?? "");
  const [effort, setEffort] = useState(issue.effort ?? "");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const shown = issue.model ?? lead?.model ?? "";
  const shownEffort = issue.effort ?? lead?.effort ?? "";

  async function submit() {
    setBusy(true);
    setError("");
    const refusal = await onSave(model.trim() || null, effort.trim() || null);
    setBusy(false);
    if (refusal !== undefined) {
      setError(refusal || t`The model was not saved.`);
      return;
    }
    setEditing(false);
  }

  return (
    <section
      aria-label={t`The model this issue runs on`}
      data-run-model
      className="grid gap-2 rounded-lg border border-border p-3"
    >
      <div className="flex items-baseline justify-between gap-2">
        <span className="text-xs font-medium text-muted-foreground">
          <Trans>This issue's model</Trans>
        </span>
        <Button
          variant="ghost"
          size="sm"
          onClick={() => {
            setModel(issue.model ?? "");
            setEffort(issue.effort ?? "");
            setError("");
            setEditing(!editing);
          }}
        >
          {editing ? <Trans>Cancel</Trans> : <Trans>Change</Trans>}
        </Button>
      </div>
      {!editing && (
        <p className="grid gap-0.5">
          <span data-run-model-value className="font-mono text-xs break-all">
            {shown || <Trans>The harness default</Trans>}
            {shownEffort && ` · ${shownEffort}`}
          </span>
          <span className="text-xs text-muted-foreground">
            {issue.model ? (
              <Trans>Set on this issue only.</Trans>
            ) : (
              <Trans>The team's, until this issue sets one.</Trans>
            )}
          </span>
        </p>
      )}
      {editing && (
        <div className="grid gap-2">
          <label className="grid gap-1 text-xs" htmlFor="issue-model">
            <Trans>Model</Trans>
            <Input
              id="issue-model"
              name="model"
              value={model}
              maxLength={200}
              placeholder={lead?.model ?? t`Harness default`}
              onChange={(event) => setModel(event.target.value)}
            />
          </label>
          <label className="grid gap-1 text-xs" htmlFor="issue-effort">
            <Trans>Effort</Trans>
            <Input
              id="issue-effort"
              name="effort"
              value={effort}
              maxLength={32}
              placeholder={lead?.effort ?? t`Harness default`}
              onChange={(event) => setEffort(event.target.value)}
            />
          </label>
          <div className="flex items-center gap-2">
            <Button size="sm" disabled={busy} onClick={() => void submit()}>
              <Trans>Save</Trans>
            </Button>
            <span className="text-xs text-muted-foreground">
              <Trans>Leave both empty to run on the team's.</Trans>
            </span>
          </div>
        </div>
      )}
      {error && (
        <p role="alert" className="text-xs text-destructive">
          {error}
        </p>
      )}
    </section>
  );
}
