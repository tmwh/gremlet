import type { components } from "@gremlet/api-client";

type Schemas = components["schemas"];
export type ChangedFile = Schemas["FileChange"];
export type ChangedCommit = Schemas["CommitSummary"];
export type RepositoryChanges = Schemas["RepositoryChanges"];
export type ChangesReport = Schemas["IssueChanges"];
export type ChangeDiff = Schemas["ChangeDiff"];
export type ChangeDocument = Schemas["ChangeDocument"];
export type ChangeScope = Schemas["ChangeScope"];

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
export const repositoryKey = (repository: RepositoryChanges) =>
  repository.repository_id ?? repository.path;

export const firstScope = (repository: RepositoryChanges): ChangeScope =>
  repository.committed.length === 0 && repository.uncommitted.length > 0
    ? "uncommitted"
    : "committed";

export type PushState = "never" | "behind" | "pushed";

export const pushState = (repository: RepositoryChanges): PushState =>
  !repository.pushed_sha
    ? "never"
    : repository.pushed_sha === repository.head_sha
      ? "pushed"
      : "behind";

/** The number of changed files across every repository, the count the Changes switch shows. */
export function changedFileCount(report: ChangesReport | undefined) {
  const paths = new Set<string>();
  for (const repository of report?.repositories ?? [])
    for (const file of [...repository.committed, ...repository.uncommitted])
      paths.add(repositoryKey(repository) + "\0" + file.path);
  return paths.size;
}
