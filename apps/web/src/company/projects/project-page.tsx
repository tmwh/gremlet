import { Button, buttonVariants } from "@gremlet/ui/components/button";
import { Trans } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { ArrowLeft } from "lucide-react";
import { useProject, useTeams } from "../queries";
import { ProjectSummary } from "./project-summary";
import { ProjectTeamTree } from "./project-team-tree";

export function ProjectPage({ projectId }: { projectId: string }) {
  const project = useProject(projectId);
  const teams = useTeams(projectId);

  return (
    <section className="mx-auto w-full max-w-6xl space-y-8 px-5 py-9 sm:px-9 sm:py-12 lg:px-12">
      <Link to="/projects" className={buttonVariants({ variant: "ghost", size: "sm" })}>
        <ArrowLeft aria-hidden className="rtl:rotate-180" />
        <Trans>Projects</Trans>
      </Link>
      {project.data ? (
        <>
          <header className="space-y-3">
            <ProjectSummary project={project.data} teamCount={teams.data?.length}>
              <h1 className="font-display text-4xl tracking-tight wrap-anywhere sm:text-5xl">
                {project.data.name}
              </h1>
            </ProjectSummary>
            <dl className="flex flex-wrap gap-x-2 text-sm text-muted-foreground">
              <dt>
                <Trans>Default worker pool</Trans>
              </dt>
              <dd className="font-medium wrap-anywhere text-foreground">
                {project.data.default_pool ?? <Trans>Any worker pool</Trans>}
              </dd>
            </dl>
          </header>
          <section className="space-y-4 border-t pt-6">
            <div>
              <h2 className="font-display text-2xl tracking-tight">
                <Trans>Teams</Trans>
              </h2>
              <p className="mt-1 text-sm text-muted-foreground">
                <Trans>Teams are listed in reporting order.</Trans>
              </p>
            </div>
            {teams.data ? (
              <ProjectTeamTree teams={teams.data} />
            ) : teams.isError ? (
              <div className="flex flex-wrap items-center gap-3">
                <p role="alert" className="text-sm text-muted-foreground">
                  <Trans>Could not load teams.</Trans>
                </p>
                <Button variant="outline" onClick={() => void teams.refetch()}>
                  <Trans>Try again</Trans>
                </Button>
              </div>
            ) : (
              <p role="status" className="text-sm text-muted-foreground">
                <Trans>Loading teams…</Trans>
              </p>
            )}
          </section>
        </>
      ) : project.isError ? (
        <div className="flex flex-wrap items-center gap-3">
          <p role="alert" className="text-sm text-muted-foreground">
            <Trans>Could not load this project.</Trans>
          </p>
          <Button variant="outline" onClick={() => void project.refetch()}>
            <Trans>Try again</Trans>
          </Button>
        </div>
      ) : !project.isEnabled ? (
        <p className="text-sm text-muted-foreground">
          <Trans>Connect to an organization to view this project.</Trans>
        </p>
      ) : (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading project…</Trans>
        </p>
      )}
    </section>
  );
}
