import { Badge } from "@gremlet/ui/components/badge";
import { Plural, Trans } from "@lingui/react/macro";
import { Folder, GitFork } from "lucide-react";
import type { ReactNode } from "react";
import type { Project } from "../queries";

export function ProjectSummary({
  project,
  teamCount,
  children,
}: {
  project: Project;
  teamCount?: number;
  children: ReactNode;
}) {
  const Icon = project.repositories.length ? GitFork : Folder;

  return (
    <div className="flex items-start gap-3">
      <div className="grid size-10 shrink-0 place-items-center rounded-lg border bg-muted text-muted-foreground">
        <Icon className="size-5" aria-hidden />
      </div>
      <div className="min-w-0 space-y-2">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          {children}
          <Badge variant="secondary" className="font-mono">
            {project.key}
          </Badge>
        </div>
        <div className="flex flex-wrap items-baseline gap-x-4 gap-y-1 text-sm text-muted-foreground">
          {project.repositories.length ? (
            <ul className="min-w-0">
              {project.repositories.map((repo) => (
                <li key={repo.id} className="wrap-anywhere">
                  {displayRemote(repo.remote_url)}
                </li>
              ))}
            </ul>
          ) : (
            <span>
              <Trans>No repository</Trans>
            </span>
          )}
          {teamCount !== undefined && (
            <span>
              <Plural value={teamCount} one="# team" other="# teams" />
            </span>
          )}
        </div>
      </div>
    </div>
  );
}

function displayRemote(remote: string) {
  if (!remote.includes("://")) return remote;
  try {
    const url = new URL(remote);
    if (!url.username && !url.password && !url.search && !url.hash) return remote;
    url.username = "";
    url.password = "";
    url.search = "";
    url.hash = "";
    return url.href;
  } catch {
    return remote;
  }
}
