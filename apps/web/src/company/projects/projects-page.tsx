import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { Trans } from "@lingui/react/macro";
import { Link, useNavigate } from "@tanstack/react-router";
import { SurfaceEmptyState } from "../../surface-page";
import { surfaces } from "../../surfaces";
import { type Team, useProjects, useTeams } from "../queries";
import { AddProjectDialog } from "./add-project-dialog";
import { ProjectSummary } from "./project-summary";
import { ProjectTeamTree } from "./project-team-tree";

export function ProjectsPage() {
  const projects = useProjects();
  const teams = useTeams();
  const navigate = useNavigate();
  const teamsByProject = new Map<string, Team[]>();
  for (const team of teams.data ?? []) {
    const projectTeams = teamsByProject.get(team.project_id);
    if (projectTeams) projectTeams.push(team);
    else teamsByProject.set(team.project_id, [team]);
  }

  return (
    <section className="mx-auto w-full max-w-6xl px-5 py-9 sm:px-9 sm:py-12 lg:px-12">
      <header className="mb-8 flex flex-wrap items-end justify-between gap-4">
        <div>
          <p className="mb-2 text-sm font-medium text-muted-foreground">
            <Trans>Organization · By project</Trans>
          </p>
          <h1 className="font-display text-5xl tracking-tight max-[760px]:text-3xl">
            <Trans>Projects</Trans>
          </h1>
          <p className="mt-3 text-sm text-muted-foreground">
            <Trans>See where your teams work and who they report to.</Trans>
          </p>
        </div>
        {projects.isEnabled && (
          <AddProjectDialog
            onCreated={(project) =>
              void navigate({ to: "/projects/$projectId", params: { projectId: project.id } })
            }
          />
        )}
      </header>
      {projects.data ? (
        projects.data.length ? (
          <div className="space-y-4">
            {projects.data.map((project) => {
              const projectTeams = teamsByProject.get(project.id) ?? [];
              return (
                <Card key={project.id} className="border bg-card shadow-none ring-0">
                  <CardContent className="space-y-4">
                    <ProjectSummary
                      project={project}
                      teamCount={teams.data ? projectTeams.length : undefined}
                    >
                      <h2 className="font-display text-2xl tracking-tight">
                        <Link
                          to="/projects/$projectId"
                          params={{ projectId: project.id }}
                          className="rounded-sm wrap-anywhere hover:underline focus-visible:outline-2 focus-visible:outline-ring"
                        >
                          {project.name}
                        </Link>
                      </h2>
                    </ProjectSummary>
                    {teams.data && <ProjectTeamTree teams={projectTeams} />}
                  </CardContent>
                </Card>
              );
            })}
            {!teams.data &&
              (teams.isError ? (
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
              ))}
          </div>
        ) : (
          <SurfaceEmptyState surface={surfaces.projects} />
        )
      ) : projects.isError ? (
        <div className="flex flex-wrap items-center gap-3">
          <p role="alert" className="text-sm text-muted-foreground">
            <Trans>Could not load projects.</Trans>
          </p>
          <Button variant="outline" onClick={() => void projects.refetch()}>
            <Trans>Try again</Trans>
          </Button>
        </div>
      ) : !projects.isEnabled ? (
        <p className="text-sm text-muted-foreground">
          <Trans>Connect to an organization to view its projects.</Trans>
        </p>
      ) : (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading projects…</Trans>
        </p>
      )}
    </section>
  );
}
