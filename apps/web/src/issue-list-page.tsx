import type { components } from "@gremlet/api-client";
import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@gremlet/ui/components/table";
import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useContext } from "react";
import { type ApiSession, ApiSessionContext } from "./api-session";
import { getInstanceUrl } from "./instance-config";
import { SurfaceEmptyState, SurfacePage } from "./surface-page";
import { surfaces } from "./surfaces";
import { useIssueList } from "./use-issue-list";
import { useWebAuth } from "./web-auth";

const statusLabels = {
  backlog: msg`Backlog`,
  todo: msg`To do`,
  in_progress: msg`In progress`,
  in_review: msg`In review`,
  needs_you: msg`Needs you`,
  blocked: msg`Blocked`,
  done: msg`Done`,
  canceled: msg`Canceled`,
} satisfies Record<components["schemas"]["IssueStatus"], MessageDescriptor>;

export function IssueListPage() {
  const auth = useWebAuth();
  const session = useContext(ApiSessionContext);
  const instance = getInstanceUrl();

  return (
    <SurfacePage surface={surfaces.issues}>
      {instance && session ? (
        <IssueResults instance={instance} session={session} />
      ) : (
        <IssueNotice>
          {auth?.state.kind === "signed-in" ? (
            <p>
              <Trans>This account does not belong to an organization yet.</Trans>
            </p>
          ) : instance ? (
            <>
              <p>
                <Trans>Sign in to view issues for your organization.</Trans>
              </p>
              <Button nativeButton={false} render={<Link to="/sign-in" />}>
                <Trans>Sign in</Trans>
              </Button>
            </>
          ) : (
            <p>
              <Trans>Connect to a Gremlet instance to view issues.</Trans>
            </p>
          )}
        </IssueNotice>
      )}
    </SurfacePage>
  );
}

function IssueResults({ instance, session }: { instance: URL; session: ApiSession }) {
  const { i18n, t } = useLingui();
  const query = useIssueList(instance, session);
  if (!query.data) {
    if (query.isError) {
      return (
        <IssueNotice>
          <p role="alert">
            <Trans>Could not load issues.</Trans>
          </p>
          <Button variant="outline" onClick={() => void query.refetch()}>
            <Trans>Try again</Trans>
          </Button>
        </IssueNotice>
      );
    }

    return (
      <Card role="status" className="border bg-card ring-0">
        <span className="sr-only">
          <Trans>Loading issues</Trans>
        </span>
        <CardContent aria-hidden className="space-y-3">
          <Skeleton className="h-6 w-full motion-reduce:animate-none" />
          <Skeleton className="h-6 w-3/4 motion-reduce:animate-none" />
          <Skeleton className="h-6 w-5/6 motion-reduce:animate-none" />
        </CardContent>
      </Card>
    );
  }

  const issues = query.data.pages.flatMap((page) => page.items);
  if (!issues.length) return <SurfaceEmptyState surface={surfaces.issues} />;

  return (
    <Card className="border bg-card py-2 ring-0">
      <CardContent>
        <Table aria-label={t`Organization issues`}>
          <TableHeader>
            <TableRow>
              <TableHead scope="col">
                <Trans>Key</Trans>
              </TableHead>
              <TableHead scope="col" className="w-full">
                <Trans>Title</Trans>
              </TableHead>
              <TableHead scope="col">
                <Trans>Status</Trans>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {issues.map((issue) => (
              <TableRow key={issue.id}>
                <TableCell className="font-mono text-xs text-muted-foreground">
                  {issue.key}
                </TableCell>
                <TableCell className="min-w-24 py-2 whitespace-normal wrap-anywhere">
                  {issue.title}
                </TableCell>
                <TableCell>
                  <Badge variant="secondary">{i18n._(statusLabels[issue.status])}</Badge>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
        {query.hasNextPage && (
          <div className="flex flex-wrap items-center justify-end gap-3 border-t py-3">
            {query.isFetchNextPageError && (
              <p role="alert" className="text-sm text-muted-foreground">
                <Trans>Could not load more issues.</Trans>
              </p>
            )}
            <Button
              variant="outline"
              disabled={query.isFetchingNextPage}
              onClick={() => void query.fetchNextPage()}
            >
              {query.isFetchingNextPage ? (
                <Trans>Loading more issues</Trans>
              ) : (
                <Trans>Load more</Trans>
              )}
            </Button>
          </div>
        )}
      </CardContent>
    </Card>
  );
}

function IssueNotice({ children }: { children: ReactNode }) {
  return (
    <Card className="border bg-card text-sm ring-0">
      <CardContent className="flex flex-wrap items-center gap-3">{children}</CardContent>
    </Card>
  );
}
