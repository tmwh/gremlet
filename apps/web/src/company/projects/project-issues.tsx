import { Button } from "@gremlet/ui/components/button";
import { Card } from "@gremlet/ui/components/card";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { useContext } from "react";
import { ApiSessionContext } from "../../api-session";
import { getInstanceUrl } from "../../instance-config";
import { IssueRows } from "../../issues/list-rows";
import { useIssueList, useMarkIssueRead } from "../../use-issue-list";
import { useProjects, useTeams } from "../queries";

/** The project's issues: the issue list with the project chosen. */
export function ProjectIssues({ projectId }: { projectId: string }) {
  const { t } = useLingui();
  const session = useContext(ApiSessionContext);
  const instance = getInstanceUrl();
  const list = useIssueList(instance, session ?? null, { project_id: projectId });
  const mark = useMarkIssueRead();
  const projects = useProjects();
  const teams = useTeams();
  const issues = list.data?.pages.flatMap((page) => page.items) ?? [];

  if (list.isError)
    return (
      <p role="alert" className="flex flex-wrap items-center gap-3 text-sm">
        <Trans>Could not load issues.</Trans>
        <Button variant="outline" onClick={() => void list.refetch()}>
          <Trans>Try again</Trans>
        </Button>
      </p>
    );
  if (!list.data) return <Skeleton className="h-24 w-full" />;
  if (issues.length === 0)
    return (
      <p className="text-sm text-muted-foreground" data-project-issues-empty>
        <Trans>This project has no issues yet.</Trans>
      </p>
    );
  return (
    <Card className="gap-0 border bg-card py-0 ring-0" data-project-issues>
      <IssueRows
        issues={issues}
        projects={new Map(projects.data?.map(({ id, name }) => [id, name]))}
        teams={new Map(teams.data?.map(({ id, name }) => [id, name]))}
        memberId={session?.memberId ?? ""}
        selected={false}
        marking={mark.isPending}
        onActive={() => undefined}
        onMarkRead={(issue) => mark.mutate(issue)}
      />
      {list.hasNextPage && (
        <div className="flex flex-wrap items-center justify-end gap-3 border-t px-4 py-3">
          <Button
            variant="outline"
            disabled={list.isFetchingNextPage}
            onClick={() => void list.fetchNextPage()}
          >
            {list.isFetchingNextPage ? t`Loading more issues` : t`Load more`}
          </Button>
        </div>
      )}
    </Card>
  );
}
