import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Input } from "@gremlet/ui/components/input";
import { Label } from "@gremlet/ui/components/label";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { type FormEvent, type ReactNode, useId, useState } from "react";
import { repositoryLabel } from "./format";
import {
  afterIssueLabels,
  fetchLabels,
  modeLabels,
  PolicySourceBadge,
  PolicyValues,
} from "./policy-values";
import {
  type FetchShape,
  type PolicyFieldsInput,
  type PolicyTarget,
  type ResolvedWorkspacePolicy,
  useClearWorkspacePolicy,
  useSetWorkspacePolicy,
  type WorkspacePolicy,
} from "./queries";

type PolicyEditorProps = {
  projectId: string;
  scope: PolicyTarget;
  stored?: WorkspacePolicy | null;
  resolved: ResolvedWorkspacePolicy;
  canEdit: boolean;
  onSaved?: () => void;
};

type RepositoryFields = NonNullable<PolicyFieldsInput["repositories"]>[number];
type RepositoryDraft = { fetch?: Exclude<FetchShape, "shallow"> | ""; paths?: string };
type NumberField = "max_workspaces" | "disk_budget_bytes" | "keep_warm" | "max_cold_wait_seconds";
type Draft = RepositoryDraft &
  Partial<Record<NumberField, string>> & {
    mode?: "worktree" | "";
    afterIssue?: "remove" | "keep_warm" | "";
    repositories?: Record<string, RepositoryDraft>;
  };

const modeNotes = {
  worktree: msg`Each issue gets its own directory using one copy of the repository on the worker.`,
  clone: msg`Each issue gets its own clone inside a container.`,
  shared: msg`Writing teams take turns using one checkout on each worker.`,
  existing: msg`Use a member’s checkout without resetting their uncommitted work.`,
};
const numericFields = [
  {
    key: "max_workspaces",
    label: msg`Most workspaces`,
    hint: msg`At the limit, the least recently used waiting workspace is parked. Running workspaces are never parked.`,
    min: 1,
    max: 10_000,
  },
  {
    key: "disk_budget_bytes",
    label: msg`Disk budget in GB`,
    hint: msg`Counts the repository copy, workspaces and saved work. A run is held if more space is needed and nothing can safely be removed.`,
    min: 1,
    max: Number.MAX_SAFE_INTEGER,
  },
  {
    key: "keep_warm",
    label: msg`Workspaces to keep warm`,
    hint: msg`How many closed workspaces to keep on each worker when “Keep the last workspaces warm” applies.`,
    min: 0,
    max: 100,
  },
  {
    key: "max_cold_wait_seconds",
    label: msg`Wait for a worker that has the repository (seconds)`,
    hint: msg`After this wait, a worker that has to fetch the repository can be used.`,
    min: 0,
    max: 86_400,
  },
] as const;

const controlClass =
  "w-full min-w-0 rounded-lg border border-input bg-background px-2.5 py-1.5 text-sm outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 max-[760px]:min-h-11 max-[760px]:text-base";
const helpClass = "text-xs leading-5 text-muted-foreground";
const gb = 1_000_000_000n;

function fromBytes(bytes: number) {
  if (!Number.isSafeInteger(bytes)) return "";
  const n = BigInt(bytes);
  const fraction = String(n % gb)
    .padStart(9, "0")
    .replace(/0+$/, "");
  return fraction ? `${n / gb}.${fraction}` : String(n / gb);
}

function numberValue(text: string, key: NumberField) {
  if (key !== "disk_budget_bytes") return /^\d+$/.test(text) ? Number(text) : NaN;
  if (!/^\d{0,7}(?:[.,]\d{1,9})?$/.test(text) || text === "") return NaN;
  const [whole, fraction = ""] = text.split(/[.,]/);
  return Number(BigInt(whole || "0") * gb + BigInt(fraction.padEnd(9, "0")));
}

function pathsFrom(text: string) {
  return [
    ...new Set(
      text
        .split(/\r?\n/)
        .map((path) => path.trim())
        .filter(Boolean)
        .map((path) => path.replace(/\/+$/, "")),
    ),
  ];
}

function validPaths(paths: string[]) {
  return (
    paths.length <= 200 &&
    paths.every(
      (path) =>
        [...path].length <= 500 &&
        !path.includes("\0") &&
        path.split("/").every((part) => part && part !== "." && part !== ".."),
    )
  );
}

function formSection(title: ReactNode, children: ReactNode) {
  return (
    <section className="min-w-0 rounded-lg border border-border bg-card text-card-foreground">
      <h3 className="border-b border-border px-4 py-3 text-sm font-semibold">{title}</h3>
      <div className="grid gap-4 p-4">{children}</div>
    </section>
  );
}

function FetchAndPaths({
  draft,
  stored,
  repository,
  onChange,
}: {
  draft: RepositoryDraft;
  stored?: Pick<RepositoryFields, "fetch" | "sparse_paths">;
  repository?: string;
  onChange: (change: RepositoryDraft) => void;
}) {
  const id = useId();
  const { t } = useLingui();
  const fetch = draft.fetch ?? stored?.fetch ?? "";
  return (
    <>
      <div className="grid min-w-0 gap-2">
        <Label htmlFor={`${id}-fetch`} className="wrap-anywhere">
          {repository ? t`What is fetched for ${repository}` : t`What is fetched`}
        </Label>
        <select
          id={`${id}-fetch`}
          className={controlClass}
          value={fetch}
          aria-describedby={`${id}-fetch-note`}
          onChange={(event) => {
            const value = event.target.value;
            if (value === "" || value === "full" || value === "blobless")
              onChange({ fetch: value });
          }}
        >
          <option value="">
            <Trans>Inherit</Trans>
          </option>
          <option value="full">{t(fetchLabels.full)}</option>
          <option value="blobless">{t(fetchLabels.blobless)}</option>
          <option value="shallow" disabled>
            {t(fetchLabels.shallow)}
          </option>
        </select>
        <p id={`${id}-fetch-note`} className={helpClass}>
          {fetch === "full" ? (
            <Trans>Every commit and every file of every commit.</Trans>
          ) : (
            <Trans>
              History without old file contents keeps every commit, so log, blame and merges work.
              Old file contents are fetched when needed.
            </Trans>
          )}{" "}
          <Trans>Recent history only is unavailable.</Trans>
        </p>
      </div>
      <div className="grid min-w-0 gap-2">
        <Label htmlFor={`${id}-paths`} className="wrap-anywhere">
          {repository ? t`Paths for ${repository}` : t`Paths`}
        </Label>
        <textarea
          id={`${id}-paths`}
          className={controlClass}
          rows={2}
          value={draft.paths ?? stored?.sparse_paths.join("\n") ?? ""}
          placeholder="apps/web"
          aria-describedby={`${id}-paths-note`}
          onChange={(event) => onChange({ paths: event.target.value })}
        />
        <p id={`${id}-paths-note`} className={helpClass}>
          <Trans>
            Name one directory per line. These paths add to inherited paths. With no paths at any
            scope, the whole tree is checked out.
          </Trans>
        </p>
      </div>
    </>
  );
}

export function PolicyEditor(props: PolicyEditorProps) {
  const { t } = useLingui();
  if (!props.canEdit) {
    return (
      <div className="grid gap-3">
        <PolicyValues resolved={props.resolved} />
        {formSection(
          <Trans>Unavailable checkout modes</Trans>,
          <ul className="grid gap-2 sm:grid-cols-3">
            {(["clone", "shared", "existing"] as const).map((option) => (
              <li
                className="grid gap-1 rounded-lg border border-border px-3 py-2 text-sm"
                key={option}
              >
                <span className="font-medium">{t(modeLabels[option])}</span>
                <span className={helpClass}>{t(modeNotes[option])}</span>
              </li>
            ))}
          </ul>,
        )}
      </div>
    );
  }
  const { projectId, scope } = props;
  return (
    <EditablePolicy key={JSON.stringify([projectId, scope.team_id, scope.worker_id])} {...props} />
  );
}

function EditablePolicy({ projectId, scope, stored, resolved, onSaved }: PolicyEditorProps) {
  const id = useId();
  const { t } = useLingui();
  const setPolicy = useSetWorkspacePolicy(projectId, scope);
  const clearPolicy = useClearWorkspacePolicy(projectId, scope);
  const [draft, setDraft] = useState<Draft>({});
  const [confirmClear, setConfirmClear] = useState(false);
  const [error, setError] = useState<string>();
  const [saved, setSaved] = useState(false);
  const pending = setPolicy.isPending || clearPolicy.isPending;
  const settings = stored?.settings;
  const mode = draft.mode ?? settings?.mode ?? "";
  const afterIssue = draft.afterIssue ?? settings?.after_issue ?? "";

  function change(patch: Draft) {
    setDraft((current) => ({ ...current, ...patch }));
    setError(undefined);
    setSaved(false);
  }

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (pending || confirmClear || Object.keys(draft).length === 0) return;
    setError(undefined);
    const fields: PolicyFieldsInput = { ...settings };
    if (draft.mode !== undefined) fields.mode = draft.mode || undefined;
    if (draft.afterIssue !== undefined) fields.after_issue = draft.afterIssue || undefined;
    if (draft.fetch !== undefined) {
      fields.fetch = draft.fetch || undefined;
      delete fields.fetch_depth;
    }
    if (draft.paths !== undefined) {
      fields.sparse_paths = pathsFrom(draft.paths);
      if (!validPaths(fields.sparse_paths)) {
        setError(t`Enter up to 200 directories inside the repository, one per line.`);
        return;
      }
    }
    const repositories = new Map(fields.repositories?.map((repo) => [repo.repository_id, repo]));
    for (const [repositoryId, changes] of Object.entries(draft.repositories ?? {})) {
      const repo: RepositoryFields = {
        sparse_paths: [],
        ...repositories.get(repositoryId),
        repository_id: repositoryId,
      };
      if (changes.fetch !== undefined) {
        repo.fetch = changes.fetch || undefined;
        delete repo.fetch_depth;
      }
      if (changes.paths !== undefined) {
        repo.sparse_paths = pathsFrom(changes.paths);
        if (!validPaths(repo.sparse_paths)) {
          setError(t`Enter up to 200 directories inside the repository, one per line.`);
          return;
        }
      }
      if (repo.fetch == null && repo.fetch_depth == null && !repo.sparse_paths.length) {
        repositories.delete(repositoryId);
      } else {
        repositories.set(repositoryId, repo);
      }
    }
    fields.repositories = [...repositories.values()];
    for (const { key, label, min, max } of numericFields) {
      const raw = draft[key]?.trim();
      if (raw === undefined) continue;
      const value = numberValue(raw, key);
      if (raw && (!Number.isSafeInteger(value) || value < min || value > max)) {
        const name = t(label);
        setError(
          key === "disk_budget_bytes"
            ? t`Enter a positive disk budget of up to 9007199.254740991 GB with at most nine decimal places.`
            : t`${name} must be a whole number between ${min} and ${max}.`,
        );
        return;
      }
      fields[key] = raw ? value : undefined;
    }
    if (fields.disk_budget_bytes != null && !Number.isSafeInteger(fields.disk_budget_bytes)) {
      setError(
        t`The stored disk budget cannot be saved exactly. Enter a new disk budget or clear the policy before saving.`,
      );
      return;
    }
    const payload = Object.fromEntries(
      Object.entries(fields).filter(
        ([, value]) => value != null && (!Array.isArray(value) || value.length),
      ),
    );
    try {
      await setPolicy.mutateAsync(payload);
    } catch {
      setError(t`Could not save the workspace policy. Try again.`);
      return;
    }
    setDraft({});
    setSaved(true);
    onSaved?.();
  }

  async function clear() {
    if (!stored || !confirmClear || pending) return;
    setError(undefined);
    try {
      await clearPolicy.mutateAsync();
    } catch {
      setError(t`Could not clear the workspace policy. Try again.`);
      return;
    }
    setConfirmClear(false);
    setDraft({});
    setSaved(true);
    onSaved?.();
  }

  return (
    <form className="min-w-0" onSubmit={save}>
      <fieldset className="grid min-w-0 gap-4" disabled={pending || confirmClear}>
        <legend className="sr-only">
          <Trans>Workspace policy</Trans>
        </legend>
        <p className={helpClass}>
          <Trans>
            Set only what differs here. Leave fields blank or choose Inherit to use the policy from
            another scope or the default.
          </Trans>
        </p>
        {formSection(
          <Trans>Checkouts</Trans>,
          <>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {(Object.keys(modeLabels) as (keyof typeof modeLabels)[]).map((option) => (
                <button
                  key={option}
                  type="button"
                  disabled={option !== "worktree"}
                  aria-pressed={(mode || resolved.mode.value) === option}
                  aria-label={t(modeLabels[option])}
                  aria-describedby={`${id}-${option}-note`}
                  className="grid gap-1 rounded-lg border border-border px-3 py-2.5 text-left text-sm outline-none hover:bg-muted focus-visible:ring-3 focus-visible:ring-ring/50 disabled:opacity-65 aria-pressed:border-ring aria-pressed:bg-muted"
                  onClick={() => change({ mode: "worktree" })}
                >
                  <span className="flex flex-wrap items-center gap-2 font-medium">
                    {t(modeLabels[option])}
                    <Badge variant="outline">
                      {option === "worktree" ? <Trans>Default</Trans> : <Trans>Unavailable</Trans>}
                    </Badge>
                  </span>
                  <span id={`${id}-${option}-note`} className={helpClass}>
                    {t(modeNotes[option])}
                  </span>
                </button>
              ))}
            </div>
            <div className="flex flex-wrap items-center gap-2 text-sm">
              {mode ? (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => change({ mode: "" })}
                >
                  <Trans>Inherit checkout mode</Trans>
                </Button>
              ) : (
                <span className="text-muted-foreground">
                  <Trans>Inherits checkout mode</Trans>
                </span>
              )}
              <span className="text-muted-foreground">
                <Trans>Effective setting:</Trans> {t(modeLabels[resolved.mode.value])}
              </span>
              <PolicySourceBadge source={resolved.mode.source} />
            </div>
            <p className={helpClass}>
              <Trans>
                Applies to workspaces made from now on. Existing ones stay as they are until their
                issue closes.
              </Trans>
            </p>
          </>,
        )}
        {formSection(
          <Trans>The repository</Trans>,
          <>
            <FetchAndPaths draft={draft} stored={settings} onChange={change} />
            {resolved.repositories.map((repository) => {
              const repositoryId = repository.repository_id;
              const name = repositoryLabel(repository.remote_url, repositoryId);
              const own = settings?.repositories.find(
                (item) => item.repository_id === repositoryId,
              );
              const changes = draft.repositories?.[repositoryId] ?? {};
              return (
                <details
                  className="min-w-0 rounded-lg border border-border px-3 py-2"
                  key={repositoryId}
                >
                  <summary className="cursor-pointer wrap-anywhere text-sm font-medium">
                    {name}
                  </summary>
                  <div className="mt-3 grid gap-3">
                    <p className={helpClass}>
                      <Trans>Override the fetch or add paths for this repository only.</Trans>
                    </p>
                    <FetchAndPaths
                      draft={changes}
                      stored={own}
                      repository={name}
                      onChange={(patch) =>
                        change({
                          repositories: {
                            ...draft.repositories,
                            [repositoryId]: { ...changes, ...patch },
                          },
                        })
                      }
                    />
                  </div>
                </details>
              );
            })}
          </>,
        )}
        {formSection(
          <Trans>Limits on each worker</Trans>,
          <>
            {numericFields.map(({ key, label, hint }) => {
              const isBudget = key === "disk_budget_bytes";
              const showNumber =
                key !== "keep_warm" ||
                afterIssue === "keep_warm" ||
                (afterIssue === "" && resolved.after_issue.value === "keep_warm") ||
                settings?.keep_warm != null ||
                draft.keep_warm !== undefined;
              const storedNumber = settings?.[key];
              const unsafeBudget =
                isBudget && storedNumber != null && !Number.isSafeInteger(storedNumber);
              const value =
                draft[key] ??
                (storedNumber == null
                  ? ""
                  : isBudget
                    ? fromBytes(storedNumber)
                    : String(storedNumber));
              return (
                <div className="contents" key={key}>
                  {key === "keep_warm" && (
                    <div className="grid min-w-0 gap-2">
                      <Label htmlFor={`${id}-after`}>
                        <Trans>When an issue closes</Trans>
                      </Label>
                      <select
                        id={`${id}-after`}
                        className={controlClass}
                        value={afterIssue}
                        onChange={(event) => {
                          const value = event.target.value;
                          if (value === "" || value === "remove" || value === "keep_warm")
                            change({ afterIssue: value });
                        }}
                      >
                        <option value="">
                          <Trans>Inherit</Trans>
                        </option>
                        <option value="remove">{t(afterIssueLabels.remove)}</option>
                        <option value="keep_warm">{t(afterIssueLabels.keep_warm)}</option>
                      </select>
                    </div>
                  )}
                  {showNumber && (
                    <div className="grid min-w-0 gap-2">
                      <Label htmlFor={`${id}-${key}`}>{t(label)}</Label>
                      <Input
                        id={`${id}-${key}`}
                        value={value}
                        inputMode={isBudget ? "decimal" : "numeric"}
                        placeholder={
                          unsafeBudget && draft[key] === undefined ? undefined : t`Inherit`
                        }
                        aria-describedby={`${id}-${key}-hint`}
                        onChange={(event) => change({ [key]: event.target.value })}
                      />
                      <p id={`${id}-${key}-hint`} className={helpClass}>
                        {t(hint)}
                      </p>
                      {unsafeBudget && draft[key] === undefined && (
                        <div className="flex flex-wrap items-center gap-2">
                          <p className={helpClass}>
                            <Trans>
                              The saved budget is too large to display exactly. Replace it or clear
                              it to inherit.
                            </Trans>
                          </p>
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            onClick={() => change({ disk_budget_bytes: "" })}
                          >
                            <Trans>Clear stored disk budget</Trans>
                          </Button>
                        </div>
                      )}
                    </div>
                  )}
                </div>
              );
            })}
            <p className={helpClass}>
              <Trans>Copies for teams that only read are unavailable.</Trans>
            </p>
          </>,
        )}
      </fieldset>
      <div className="mt-4 flex flex-wrap items-center gap-2">
        {confirmClear ? (
          <>
            <p className="w-full text-sm text-muted-foreground">
              <Trans>
                Clear every setting saved here? The inherited or default policy will apply.
              </Trans>
            </p>
            <Button type="button" variant="destructive" disabled={pending} onClick={clear}>
              <Trans>Confirm clear</Trans>
            </Button>
            <Button
              type="button"
              variant="outline"
              disabled={pending}
              onClick={() => setConfirmClear(false)}
            >
              <Trans>Cancel</Trans>
            </Button>
          </>
        ) : (
          <>
            <Button type="submit" disabled={pending || Object.keys(draft).length === 0}>
              <Trans>Save workspace policy</Trans>
            </Button>
            {stored && (
              <Button
                type="button"
                variant="outline"
                disabled={pending}
                onClick={() => setConfirmClear(true)}
              >
                {scope.team_id || scope.worker_id ? (
                  <Trans>Clear override</Trans>
                ) : (
                  <Trans>Reset project policy</Trans>
                )}
              </Button>
            )}
          </>
        )}
      </div>
      {error && (
        <p role="alert" className="mt-2 text-sm text-destructive">
          {error}
        </p>
      )}
      {saved && (
        <p role="status" className="mt-2 text-sm text-muted-foreground">
          <Trans>Workspace policy updated.</Trans>
        </p>
      )}
    </form>
  );
}
