import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@gremlet/ui/components/dialog";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { type Team, useProject, useTeams } from "../queries";
import { useCanAddTeam } from "../teams/hire-dialog";
import { useTemplate } from "../templates/template-api";
import { HireRequestCard, HireState } from "./hire-card";
import { modeLabels, modeSentences, TeamHiringPolicy } from "./hiring-policy";
import { type HireRequest, useEffectiveHiringPolicy, useHires } from "./staffing-api";
import { DismissTeamDialog, HireOneDialog, KeepTeamDialog } from "./staffing-dialogs";

// The first blocks of a team's settings: what it may hire by itself, the kinds of team its
// template lists under it, the hiring policy in force, and its hire requests. A team hired on
// demand also says so here, with Keep and Dismiss.
export function TeamStaffing({ team }: { team: Team }) {
  const project = useProject(team.project_id).data;
  const readOnly = Boolean(team.archived_at || team.dismissed_at);
  return (
    <>
      {team.origin === "on_demand" && !readOnly && <OnDemand team={team} />}
      <Card data-staffing>
        <CardContent className="grid gap-4">
          <h3 className="font-medium">
            <Trans>Staffing</Trans>
          </h3>
          <Mode team={team} />
          <Ranges team={team} readOnly={readOnly} />
        </CardContent>
      </Card>
      {team.template && <TeamHiringPolicy team={team} projectName={project?.name} />}
      <HireRequests team={team} />
    </>
  );
}

function OnDemand({ team }: { team: Team }) {
  const canManage = useCanAddTeam();
  const [open, setOpen] = useState<"keep" | "dismiss">();
  return (
    <Card data-on-demand>
      <CardContent className="flex flex-wrap items-center gap-3">
        <p className="min-w-0 flex-1 text-sm">
          <Trans>
            Hired on demand. A managing team or a person can dismiss it; hiring this kind of team
            again brings it back with its memory.
          </Trans>
        </p>
        {canManage && (
          <>
            <Button variant="outline" onClick={() => setOpen("keep")}>
              <Trans>Keep this team</Trans>
            </Button>
            <Button variant="outline" onClick={() => setOpen("dismiss")}>
              <Trans>Dismiss</Trans>
            </Button>
          </>
        )}
      </CardContent>
      {open === "keep" && (
        <KeepTeamDialog team={team} open onOpenChange={() => setOpen(undefined)} />
      )}
      {open === "dismiss" && (
        <DismissTeamDialog team={team} open onOpenChange={() => setOpen(undefined)} />
      )}
    </Card>
  );
}

function Mode({ team }: { team: Team }) {
  const { i18n } = useLingui();
  const effective = useEffectiveHiringPolicy(team.id);
  const mode = effective.data?.mode.value ?? "propose";
  if (!effective.data) return null;
  return (
    <p className="text-sm" data-hiring-mode={mode}>
      <span className="font-medium">{i18n._(modeLabels[mode])}.</span>{" "}
      <span className="text-muted-foreground">{i18n._(modeSentences[mode])}</span>
    </p>
  );
}

// One row per kind of team the template version the team was made from lists under it, with
// its range; the numbers are the template's, not the team's.
function Ranges({ team, readOnly }: { team: Team; readOnly: boolean }) {
  const { t } = useLingui();
  const canManage = useCanAddTeam();
  const template = useTemplate(team.template?.template ?? "", team.template?.version);
  const teams = useTeams().data ?? [];
  const [hiring, setHiring] = useState<string>();
  if (!team.template) {
    return (
      <p className="text-sm text-muted-foreground">
        <Trans>
          {team.name} was hired blank, so it lists no kinds of team to hire. A managing team is
          hired from a tree template.
        </Trans>
      </p>
    );
  }
  const children = template.data?.version.children ?? [];
  if (template.data && children.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        <Trans>Its template lists no kinds of team under it, so it has nothing to hire.</Trans>
      </p>
    );
  }
  return (
    <div className="grid gap-2">
      <ul className="divide-y rounded-lg border" data-ranges>
        {children.map((entry) => {
          const now = teams.filter(
            (other) => other.parent_team_id === team.id && other.template?.child_key === entry.key,
          ).length;
          return (
            <li
              key={entry.key}
              className="flex flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2 text-sm"
              data-range={entry.key}
            >
              <span className="min-w-0 flex-1">
                <span className="font-medium">{entry.key}</span>
                <span className="text-muted-foreground">
                  {" · "}
                  <Trans>
                    {now} now · {entry.min_standing} standing · up to {entry.max_total}
                  </Trans>
                </span>
              </span>
              {canManage && !readOnly && (
                <Button variant="outline" size="sm" onClick={() => setHiring(entry.key)}>
                  <Trans>Hire one</Trans>
                </Button>
              )}
            </li>
          );
        })}
      </ul>
      <p className="text-xs text-muted-foreground">
        <Trans>
          From{" "}
          <Link
            to="/settings/templates"
            search={{ template: team.template.template }}
            className="text-link underline-offset-4 hover:underline"
          >
            {team.template.template}
          </Link>
          , version {team.template.version}. The ranges are the template's; a new version does not
          reach this team.
        </Trans>
      </p>
      {template.isError && (
        <p role="alert" className="text-sm text-muted-foreground">
          {t`Could not read the template.`}
        </p>
      )}
      {hiring && (
        <HireOneDialog
          managing={team}
          childKey={hiring}
          open
          onOpenChange={(next) => !next && setHiring(undefined)}
        />
      )}
    </div>
  );
}

function HireRequests({ team }: { team: Team }) {
  const { i18n } = useLingui();
  const hires = useHires(team.id);
  const [shown, setShown] = useState<HireRequest>();
  return (
    <Card data-hire-requests>
      <CardContent className="grid gap-3">
        <h3 className="font-medium">
          <Trans>Hire requests</Trans>
        </h3>
        {!hires.data ? (
          hires.isError ? (
            <p role="alert" className="text-sm text-muted-foreground">
              <Trans>Could not load the hire requests.</Trans>
            </p>
          ) : (
            <p role="status" className="text-sm text-muted-foreground">
              <Trans>Loading hire requests…</Trans>
            </p>
          )
        ) : hires.data.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            <Trans>{team.name} has made no hire request.</Trans>
          </p>
        ) : (
          <ul className="divide-y rounded-lg border">
            {hires.data.map((hire) => (
              <li key={hire.id}>
                <button
                  type="button"
                  onClick={() => setShown(hire)}
                  className="flex w-full flex-wrap items-center gap-2 px-3 py-2 text-left text-sm hover:bg-accent/50"
                  data-hire-row={hire.child_key}
                >
                  <span className="min-w-0 flex-1 font-medium">
                    <Trans>A {hire.child_key} team</Trans>
                    {hire.revived && (
                      <Badge variant="outline" className="ms-2">
                        <Trans>Brings one back</Trans>
                      </Badge>
                    )}
                  </span>
                  <HireState hire={hire} />
                  <span className="text-xs text-muted-foreground">
                    {i18n.date(hire.created_at, { dateStyle: "medium" })}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </CardContent>
      <Dialog open={Boolean(shown)} onOpenChange={(next) => !next && setShown(undefined)}>
        <DialogContent className="sm:max-w-xl">
          <DialogHeader>
            <DialogTitle>
              <Trans>Hire request</Trans>
            </DialogTitle>
          </DialogHeader>
          {shown && <HireRequestCard hire={shown} />}
        </DialogContent>
      </Dialog>
    </Card>
  );
}
