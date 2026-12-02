import { Button, buttonVariants } from "@gremlet/ui/components/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@gremlet/ui/components/tabs";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { ArrowLeft } from "lucide-react";
import { SecretSettings } from "../../secrets/secret-settings";
import { PauseControls } from "../orchestration/controls";
import { useProject, useTeams } from "../queries";
import { ProjectHiring } from "../staffing/hiring-policy";
import { HireDialog, useCanAddTeam } from "../teams/hire-dialog";
import { ProjectWorkspace } from "../workspace/project-workspace";
import { ProjectContext } from "./project-context";
import { ProjectIntake } from "./project-intake";
import { ProjectIssues } from "./project-issues";
import { ProjectSummary } from "./project-summary";
import { ProjectTeams } from "./team-tree";

export type ProjectTab = "teams" | "issues" | "context" | "workspace" | "settings";

const tabs: ProjectTab[] = ["teams", "issues", "context", "workspace", "settings"];

export function ProjectPage({
  projectId,
  tab,
  onTabChange,
}: {
  projectId: string;
  tab: ProjectTab;
  onTabChange: (tab: ProjectTab) => void;
}) {
  const { t } = useLingui();
  const project = useProject(projectId);
  const teams = useTeams(projectId);
  const canAddTeam = useCanAddTeam();

  return (
    <section className="mx-auto w-full max-w-6xl space-y-8 px-5 py-9 sm:px-9 sm:py-12 lg:px-12">
      <Link to="/projects" className={buttonVariants({ variant: "ghost", size: "sm" })}>
        <ArrowLeft aria-hidden className="rtl:rotate-180" />
        <Trans>Projects</Trans>
      </Link>
      {project.data ? (
        <>
          <header className="space-y-3">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <ProjectSummary project={project.data} teamCount={teams.data?.length}>
                <h1 className="font-display text-4xl tracking-tight wrap-anywhere sm:text-5xl">
                  {project.data.name}
                </h1>
              </ProjectSummary>
              {!project.data.archived_at && (
                <PauseControls kind="project" id={project.data.id} name={project.data.name} />
              )}
            </div>
            <dl className="flex flex-wrap gap-x-2 text-sm text-muted-foreground">
              <dt>
                <Trans>Default worker pool</Trans>
              </dt>
              <dd className="font-medium wrap-anywhere text-foreground">
                {project.data.default_pool ?? <Trans>Any worker pool</Trans>}
              </dd>
            </dl>
          </header>
          <Tabs
            key={projectId}
            value={tab}
            onValueChange={(value) => {
              const next = tabs.find((tab) => tab === value);
              if (next) onTabChange(next);
            }}
            className="gap-5"
          >
            <div className="border-b">
              <TabsList
                variant="line"
                aria-label={t`Project sections`}
                className="max-w-full max-[430px]:w-full"
              >
                <TabsTrigger
                  value="teams"
                  className="px-3 max-[430px]:flex-1 max-[430px]:px-1 max-[360px]:text-xs"
                >
                  <Trans>Teams</Trans>
                </TabsTrigger>
                <TabsTrigger
                  value="issues"
                  className="px-3 max-[430px]:flex-1 max-[430px]:px-1 max-[360px]:text-xs"
                >
                  <Trans>Issues</Trans>
                </TabsTrigger>
                <TabsTrigger
                  value="context"
                  className="px-3 max-[430px]:flex-1 max-[430px]:px-1 max-[360px]:text-xs"
                >
                  <Trans>Context</Trans>
                </TabsTrigger>
                <TabsTrigger
                  value="workspace"
                  className="px-3 max-[430px]:flex-1 max-[430px]:px-1 max-[360px]:text-xs"
                >
                  <Trans>Workspace</Trans>
                </TabsTrigger>
                <TabsTrigger
                  value="settings"
                  className="px-3 max-[430px]:flex-1 max-[430px]:px-1 max-[360px]:text-xs"
                >
                  <Trans>Settings</Trans>
                </TabsTrigger>
              </TabsList>
            </div>
            <TabsContent value="teams" className="space-y-4">
              <div className="flex flex-wrap items-end justify-between gap-3">
                <div>
                  <h2 className="font-display text-2xl tracking-tight">
                    <Trans>Teams</Trans>
                  </h2>
                  <p className="mt-1 text-sm text-muted-foreground">
                    <Trans>
                      Who answers to whom. Work comes down the lines as issues, and what blocks a
                      team goes back up.
                    </Trans>
                  </p>
                </div>
                {canAddTeam && !project.data.archived_at && <HireDialog projectId={projectId} />}
              </div>
              <ProjectTeams projectId={projectId} />
            </TabsContent>
            <TabsContent value="issues">
              <ProjectIssues projectId={projectId} />
            </TabsContent>
            <TabsContent value="context">
              <ProjectContext project={project.data} />
            </TabsContent>
            <TabsContent value="workspace">
              <ProjectWorkspace project={project.data} />
            </TabsContent>
            <TabsContent value="settings" className="grid gap-5">
              <ProjectIntake projectId={project.data.id} />
              <ProjectHiring project={project.data} />
              <SecretSettings scope={{ kind: "project", id: project.data.id }} />
            </TabsContent>
          </Tabs>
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
