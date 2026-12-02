import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@gremlet/ui/components/tabs";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { ChevronRight, Folder, UsersRound } from "lucide-react";
import { PauseControls } from "../orchestration/controls";
import { type Team, useProject, useProjects, useTeam, useTeams } from "../queries";
import { OnDemandBanner } from "../staffing/on-demand-banner";
import { accessLabels, harnessLabels } from "./fields";
import { Gremlin } from "./gremlin";
import { HireDialog, useCanAddTeam } from "./hire-dialog";
import { TeamChat } from "./team-chat";
import { TeamContext } from "./team-context";
import { TeamQueue } from "./team-queue";
import { TeamRoster } from "./team-roster";
import { TeamSettings } from "./team-settings";

export function TeamsPage() {
  const teams = useTeams();
  const projects = useProjects();
  const canAddTeam = useCanAddTeam();
  const { i18n } = useLingui();

  return (
    <section className="mx-auto w-full max-w-6xl px-5 py-8 sm:px-9">
      <h1 className="font-display text-3xl tracking-tight">
        <Trans>Teams</Trans>
      </h1>
      <p className="mt-2 text-sm text-muted-foreground">
        <Trans>Find your teams and manage their rosters and settings.</Trans>
      </p>
      <div className="mt-6">
        {!teams.data ? (
          teams.isError ? (
            <LoadError retry={() => void teams.refetch()}>
              <Trans>Couldn’t load teams.</Trans>
            </LoadError>
          ) : (
            <Skeleton className="h-24 w-full" />
          )
        ) : teams.data.length === 0 ? (
          <Card>
            <CardContent className="grid justify-items-center gap-2 py-8 text-center">
              <UsersRound className="mb-2 size-7 text-muted-foreground" aria-hidden />
              <h2 className="font-medium">
                <Trans>No teams yet</Trans>
              </h2>
              {canAddTeam && projects.data?.some((project) => !project.archived_at) ? (
                <div className="mt-2">
                  <HireDialog />
                </div>
              ) : (
                <Link to="/projects" className="text-sm text-primary underline underline-offset-4">
                  <Trans>Browse projects</Trans>
                </Link>
              )}
            </CardContent>
          </Card>
        ) : (
          <ul className="grid gap-3 md:grid-cols-2">
            {teams.data.map((team) => {
              const lead = team.agents.find((agent) => agent.kind === "lead");
              return (
                <li key={team.id}>
                  <Link
                    to="/teams/$teamId"
                    params={{ teamId: team.id }}
                    className="flex h-full items-start gap-3 rounded-lg border bg-card p-4 text-card-foreground outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    <Gremlin seed={lead?.avatar_seed ?? team.id} />
                    <div className="min-w-0 flex-1">
                      <p className="text-sm font-medium break-words">{team.name}</p>
                      <p className="mt-0.5 font-mono text-xs text-muted-foreground">{team.key}</p>
                      {team.purpose && (
                        <p className="mt-2 line-clamp-2 text-sm text-muted-foreground">
                          {team.purpose}
                        </p>
                      )}
                      <div className="mt-3 flex flex-wrap gap-2">
                        <Badge variant="secondary">{i18n._(harnessLabels[team.harness])}</Badge>
                        {team.repo_access !== "write" && (
                          <Badge variant="outline">{i18n._(accessLabels[team.repo_access])}</Badge>
                        )}
                      </div>
                    </div>
                    <ChevronRight className="mt-1 size-4 text-muted-foreground" aria-hidden />
                  </Link>
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </section>
  );
}

export type TeamTab = "chat" | "roster" | "context" | "settings" | "queue";
type TeamTabs = { tab: TeamTab; onTabChange: (tab: TeamTab) => void };

export function TeamPage({ teamId, tab, onTabChange }: TeamTabs & { teamId: string }) {
  const team = useTeam(teamId);
  return (
    <section className="mx-auto w-full max-w-6xl min-w-0 px-5 py-8 sm:px-9">
      {!team.data ? (
        team.isError ? (
          <LoadError retry={() => void team.refetch()}>
            <Trans>Couldn’t load this team.</Trans>
          </LoadError>
        ) : (
          <Skeleton className="h-32 w-full" />
        )
      ) : (
        <TeamDetails team={team.data} tab={tab} onTabChange={onTabChange} />
      )}
    </section>
  );
}

function TeamDetails({ team, tab, onTabChange }: TeamTabs & { team: Team }) {
  const { t, i18n } = useLingui();
  const project = useProject(team.project_id);
  const lead = team.agents.find((agent) => agent.kind === "lead");
  return (
    <>
      <header className="mb-5">
        <Link
          to="/projects/$projectId"
          params={{ projectId: team.project_id }}
          className="mb-3 inline-flex items-center gap-2 text-sm text-muted-foreground hover:text-foreground hover:underline max-[760px]:mb-1 max-[760px]:min-h-11"
        >
          <Folder className="size-4" aria-hidden />
          {project.data?.name || team.key.split("/")[0] || t`Project`}
        </Link>
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="flex min-w-0 items-start gap-3">
            <Gremlin seed={lead?.avatar_seed ?? team.id} size="large" />
            <div className="min-w-0">
              <h1 className="font-display text-3xl tracking-tight break-words">{team.name}</h1>
              {team.purpose && <p className="mt-1 text-sm text-muted-foreground">{team.purpose}</p>}
            </div>
          </div>
          {!team.archived_at && !team.dismissed_at && (
            <PauseControls kind="team" id={team.id} name={team.name} />
          )}
        </div>
        <div className="mt-4 flex flex-wrap gap-2">
          <Badge variant="secondary">{i18n._(harnessLabels[team.harness])}</Badge>
          <Badge variant="outline">{i18n._(accessLabels[team.repo_access])}</Badge>
          {team.target_worker_id ? (
            <Badge variant="outline">
              <Trans>Pinned worker</Trans>
            </Badge>
          ) : (
            <Badge variant="outline">
              {team.target_pool || project.data?.default_pool || t`Project default pool`}
            </Badge>
          )}
          {team.archived_at ? (
            <Badge variant="outline">
              <Trans>Archived</Trans>
            </Badge>
          ) : team.dismissed_at ? (
            <Badge variant="outline">
              <Trans>Dismissed</Trans>
            </Badge>
          ) : (
            team.origin === "on_demand" && (
              <Badge variant="outline">
                <Trans>On demand</Trans>
              </Badge>
            )
          )}
        </div>
      </header>
      <OnDemandBanner team={team} />
      <Tabs
        value={tab}
        onValueChange={(value) => {
          if (
            value === "chat" ||
            value === "queue" ||
            value === "roster" ||
            value === "context" ||
            value === "settings"
          )
            onTabChange(value);
        }}
        className="gap-5"
      >
        <div className="border-b">
          <TabsList
            variant="line"
            aria-label={t`Team sections`}
            className="max-w-full max-[430px]:w-full"
          >
            <TabsTrigger
              value="chat"
              className="px-3 max-[430px]:flex-1 max-[430px]:px-1 max-[360px]:text-xs"
            >
              <Trans>Chat</Trans>
            </TabsTrigger>
            <TabsTrigger
              value="queue"
              className="px-3 max-[430px]:flex-1 max-[430px]:px-1 max-[360px]:text-xs"
            >
              <Trans>Queue</Trans>
            </TabsTrigger>
            <TabsTrigger
              value="roster"
              className="px-3 max-[430px]:flex-1 max-[430px]:px-1 max-[360px]:text-xs"
            >
              <Trans>Roster</Trans>
            </TabsTrigger>
            <TabsTrigger
              value="context"
              className="px-3 max-[430px]:flex-1 max-[430px]:px-1 max-[360px]:text-xs"
            >
              <Trans>Context</Trans>
            </TabsTrigger>
            <TabsTrigger
              value="settings"
              className="px-3 max-[430px]:flex-1 max-[430px]:px-1 max-[360px]:text-xs"
            >
              <Trans>Settings</Trans>
            </TabsTrigger>
          </TabsList>
        </div>
        <TabsContent value="chat">
          <TeamChat team={team} />
        </TabsContent>
        <TabsContent value="queue">
          <TeamQueue team={team} />
        </TabsContent>
        <TabsContent value="roster" keepMounted>
          <TeamRoster team={team} />
        </TabsContent>
        <TabsContent value="context">
          <TeamContext team={team} />
        </TabsContent>
        <TabsContent value="settings" keepMounted>
          <TeamSettings team={team} projectVisibility={project.data?.visibility} />
        </TabsContent>
      </Tabs>
    </>
  );
}

function LoadError({ children, retry }: { children: React.ReactNode; retry: () => void }) {
  return (
    <div className="flex flex-wrap items-center gap-3 rounded-lg border p-4 text-sm">
      <p role="alert">{children}</p>
      <Button onClick={retry} variant="outline" size="sm">
        <Trans>Try again</Trans>
      </Button>
    </div>
  );
}
