import { Label } from "@gremlet/ui/components/label";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";
import type { Project, Team } from "../queries";
import { repositoryLabel } from "../workspace/format";

export const harnessLabels = {
  claude_code: msg`Claude Code`,
  codex: msg`Codex CLI`,
  oh_my_pi: msg`oh-my-pi`,
};

export const accessLabels = {
  write: msg`Write`,
  read: msg`Read only`,
  none: msg`No checkout`,
};

export const accessRank = { none: 0, read: 1, write: 2 };
export const accessOptions = ["write", "read", "none"] as const;

export const controlClass =
  "w-full min-w-0 rounded-lg border border-input bg-background px-2.5 py-1.5 text-base outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:opacity-50 md:text-sm";

export const listItems = (value: string) => [
  ...new Set(
    value
      .split(/[,\n]/)
      .map((item) => item.trim())
      .filter(Boolean),
  ),
];

/// The per-repository levels someone set, from the JSON object the form carries.
export function repositoriesOf(value: string): Record<string, string> {
  try {
    const parsed: unknown = JSON.parse(value || "{}");
    return parsed && typeof parsed === "object" && !Array.isArray(parsed)
      ? (parsed as Record<string, string>)
      : {};
  } catch {
    return {};
  }
}

/// The rows to send for the levels someone set: a repository left on inherit is not a row, and
/// an empty list clears every row the team or the agent has.
export function repositoryRows(
  value: string,
): { repository_id: string; repo_access: Team["repo_access"] }[] {
  return Object.entries(repositoriesOf(value))
    .filter(([, access]) => access)
    .map(([repository_id, repo_access]) => ({
      repository_id,
      repo_access: repo_access as Team["repo_access"],
    }));
}

/// One level per repository of the project, over the level above it (TEAM-20): a repository left
/// on inherit takes the team's, or for a subagent its team's effective level. `ceiling` caps what
/// may be chosen per repository, which is how a subagent never widens its team.
export function RepositoryAccessFields({
  id,
  value,
  repositories,
  ceiling,
  disabled,
  onChange,
}: {
  id: string;
  /// The rows as stored: a JSON object of repository id to level, empty for none.
  value: string;
  repositories: Project["repositories"];
  /// The level each repository may not be raised above, by repository id.
  ceiling?: Record<string, string>;
  disabled?: boolean;
  onChange: (next: string) => void;
}) {
  const { t, i18n } = useLingui();
  const rows = repositoriesOf(value);
  function set(repository: string, access: string) {
    const next = { ...rows };
    if (access) next[repository] = access;
    else delete next[repository];
    onChange(JSON.stringify(next));
  }
  if (!repositories.length) {
    return (
      <p className="text-xs leading-5 text-muted-foreground">
        <Trans>The project has no repositories yet.</Trans>
      </p>
    );
  }
  return (
    <fieldset className="grid gap-3" disabled={disabled}>
      <legend className="mb-1 text-sm font-medium">
        <Trans>Per-repository access</Trans>
      </legend>
      {repositories.map((repository) => {
        const cap = ceiling?.[repository.id];
        const chosen = rows[repository.id] ?? "";
        return (
          <div className="grid gap-1" key={repository.id}>
            <Label htmlFor={`${id}-${repository.id}`}>
              {repositoryLabel(repository.remote_url, repository.id)}
            </Label>
            <select
              id={`${id}-${repository.id}`}
              className={controlClass}
              value={chosen}
              onChange={(event) => set(repository.id, event.target.value)}
            >
              <option value="">{cap ? t`Inherit team access` : t`Inherit the team's level`}</option>
              {accessOptions
                .filter(
                  (value) =>
                    !cap ||
                    value === chosen ||
                    accessRank[value] <= accessRank[cap as Team["repo_access"]],
                )
                .map((value) => (
                  <option key={value} value={value}>
                    {i18n._(accessLabels[value])}
                  </option>
                ))}
            </select>
          </div>
        );
      })}
    </fieldset>
  );
}

export function Field({
  id,
  label,
  hint,
  children,
}: {
  id: string;
  label: ReactNode;
  hint?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="grid min-w-0 gap-2">
      <Label htmlFor={id}>{label}</Label>
      {children}
      {hint && (
        <p id={`${id}-hint`} className="text-xs leading-5 text-muted-foreground">
          {hint}
        </p>
      )}
    </div>
  );
}
