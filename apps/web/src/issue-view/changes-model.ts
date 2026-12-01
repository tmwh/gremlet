export type ChangeStatus =
  | "added"
  | "modified"
  | "deleted"
  | "renamed"
  | "copied"
  | "type_changed"
  | "untracked";

export type DiffState = "stored" | "too_large" | "binary" | "not_stored";

export type ChangedFile = {
  path: string;
  old_path: string | null;
  status: ChangeStatus;
  additions: number | null;
  deletions: number | null;
  binary: boolean;
  diff: DiffState;
  diff_bytes: number | null;
};

export type ChangedCommit = {
  sha: string;
  author_name: string;
  author_email: string;
  authored_at: string;
  subject: string;
};

export type RepositoryChanges = {
  repository_id: string;
  remote_url: string;
  path: string;
  branch: string | null;
  base_ref: string;
  base_sha: string;
  head_sha: string;
  pushed_sha: string | null;
  commits: ChangedCommit[];
  commits_truncated: boolean;
  committed: ChangedFile[];
  uncommitted: ChangedFile[];
  files_truncated: boolean;
};

export type ChangesReport = {
  issue_id: string;
  run_id: string | null;
  attempt: number;
  reported_at: string;
  worker_id: string;
  workspace: "live" | "parked" | "released" | "unknown";
  reports: { run_id: string; attempt: number; reported_at: string }[];
  repositories: RepositoryChanges[];
};

export type ChangeScope = "committed" | "uncommitted";

export type ChangeDiff = {
  path: string;
  old_path: string | null;
  scope: ChangeScope;
  status: ChangeStatus;
  binary: boolean;
  state: DiffState;
  size_bytes: number | null;
  limit_bytes: number;
  diff: string | null;
};

export const repositoryName = (remoteUrl: string) =>
  remoteUrl
    .replace(/\.git$/, "")
    .split(/[/:]/)
    .filter(Boolean)
    .slice(-2)
    .join("/");

export function sumLines(files: ChangedFile[]) {
  let added = 0;
  let removed = 0;
  for (const file of files) {
    added += file.additions ?? 0;
    removed += file.deletions ?? 0;
  }
  return { added, removed };
}

/** The scope to open first: what the run left uncommitted is what is still moving. */
export const firstScope = (repository: RepositoryChanges): ChangeScope =>
  repository.committed.length === 0 && repository.uncommitted.length > 0
    ? "uncommitted"
    : "committed";

export type PushState = "never" | "behind" | "pushed";

export const pushState = (repository: RepositoryChanges): PushState =>
  repository.pushed_sha === null
    ? "never"
    : repository.pushed_sha === repository.head_sha
      ? "pushed"
      : "behind";

/** The number of changed files across every repository, the count the Changes switch shows. */
export function changedFileCount(report: ChangesReport | undefined) {
  const paths = new Set<string>();
  for (const repository of report?.repositories ?? [])
    for (const file of [...repository.committed, ...repository.uncommitted])
      paths.add(repository.repository_id + "\0" + file.path);
  return paths.size;
}
