import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";
import { useMembers } from "../../issue-view/queries";
import { sentence } from "../../issue-view/terminal-access";
import { useCompany, useTeams } from "../queries";
import {
  type AccessTarget,
  type GrantSubject,
  useAccessGrants,
  useGiveAccess,
  useRemoveAccess,
} from "./access-queries";

const failure = (error: unknown) =>
  error instanceof Error && error.message ? sentence(error.message) : "";

/**
 * Who has access to a private project or team (IAM-4): owners and admins see every private one
 * without a grant, the members given it with who gave it and when, and the teams whose runs read
 * through it. A grant to a team is not a grant to a person: it opens what it names to that team's
 * runs and to the runs of the teams above it.
 */
export function AccessBlock({
  target,
  visibility,
  what,
}: {
  target: AccessTarget;
  visibility: "organization" | "private";
  what: "project" | "team";
}) {
  const { t, i18n } = useLingui();
  const company = useCompany();
  const grants = useAccessGrants(target);
  const members = useMembers().data ?? [];
  const teams = (useTeams().data ?? []).filter((entry) => !entry.archived_at);
  const remove = useRemoveAccess(target);
  const [giving, setGiving] = useState(false);
  const [error, setError] = useState("");
  const mayChange = company.role === "owner" || company.role === "admin";
  const given = grants.data;
  const when = (iso: string) =>
    i18n.date(new Date(iso), { dateStyle: "medium", timeStyle: "short" });

  if (visibility !== "private") {
    return (
      <section aria-label={t`Who has access`}>
        <Card className="py-4">
          <CardContent className="grid gap-1">
            <h2 className="text-base font-semibold">
              <Trans>Who has access</Trans>
            </h2>
            <p className="text-sm text-muted-foreground">
              {what === "project"
                ? t`Everyone in the organization sees this project.`
                : t`Everyone in the organization sees this team.`}
            </p>
          </CardContent>
        </Card>
      </section>
    );
  }

  async function revoke(subject: GrantSubject, name: string) {
    setError("");
    try {
      await remove.mutateAsync(subject);
    } catch (refusal) {
      setError(failure(refusal) || t`Could not take ${name}'s access away. Try again.`);
    }
  }

  return (
    <section aria-label={t`Who has access`}>
      <Card className="py-4">
        <CardContent className="grid gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-base font-semibold">
              <Trans>Who has access</Trans>
            </h2>
            {mayChange && (
              <Button variant="outline" size="sm" onClick={() => setGiving(true)}>
                <Trans>Give access</Trans>
              </Button>
            )}
          </div>
          <p className="text-sm text-muted-foreground">
            {what === "project"
              ? t`Only the people and teams given access see this private project.`
              : t`Only the people and teams given access see this private team.`}
            {` `}
            <Trans>Owners and admins see every private project and team.</Trans>
          </p>
          {grants.isError && (
            <p role="alert" className="text-sm text-muted-foreground">
              <Trans>Couldn’t load who has access.</Trans>
            </p>
          )}
          {given && given.items.length === 0 && given.teams.length === 0 && (
            <p className="text-sm text-muted-foreground">
              <Trans>Nobody else has access.</Trans>
            </p>
          )}
          {given && (given.items.length > 0 || given.teams.length > 0) && (
            <ul className="grid gap-2">
              {given.items.map((grant) => (
                <li key={grant.member_id} className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span className="text-sm font-medium">{grant.name}</span>
                  <span className="text-xs text-muted-foreground">
                    {`${grant.granted_by_member_id ? t`Given by ${members.find((entry) => entry.id === grant.granted_by_member_id)?.name ?? t`a member`} on ${when(grant.created_at)}` : t`Given on ${when(grant.created_at)}`}`}
                  </span>
                  {mayChange && (
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={remove.isPending}
                      onClick={() => void revoke({ memberId: grant.member_id }, grant.name)}
                    >
                      <Trans>Remove access</Trans>
                    </Button>
                  )}
                </li>
              ))}
              {given.teams.map((grant) => (
                <li key={grant.team_id} className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span className="text-sm font-medium">{grant.name}</span>
                  <span className="text-xs text-muted-foreground">
                    {`${t`Team`} · ${t`Given on ${when(grant.created_at)}`}`}
                  </span>
                  {mayChange && (
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={remove.isPending}
                      onClick={() => void revoke({ subjectTeamId: grant.team_id }, grant.name)}
                    >
                      <Trans>Remove access</Trans>
                    </Button>
                  )}
                </li>
              ))}
            </ul>
          )}
          {error && (
            <p role="alert" className="text-sm text-status-failed">
              {error}
            </p>
          )}
          {mayChange && given && (
            <GiveAccessDialog
              target={target}
              open={giving}
              onOpenChange={setGiving}
              what={what}
              memberIds={new Set(given.items.map((grant) => grant.member_id))}
              teamIds={new Set(given.teams.map((grant) => grant.team_id))}
              suggested={new Set(given.suggested.map((entry) => entry.member_id))}
              members={members}
              teams={teams}
            />
          )}
        </CardContent>
      </Card>
    </section>
  );
}

function GiveAccessDialog({
  target,
  open,
  onOpenChange,
  what,
  memberIds,
  teamIds,
  suggested,
  members,
  teams,
}: {
  target: AccessTarget;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  what: "project" | "team";
  memberIds: Set<string>;
  teamIds: Set<string>;
  suggested: Set<string>;
  members: { id: string; name: string; role: string }[];
  teams: { id: string; name: string }[];
}) {
  const { t } = useLingui();
  const give = useGiveAccess(target);
  const [ticked, setTicked] = useState<string[]>([]);
  const [error, setError] = useState("");
  const openToMembers = members.filter((entry) => !memberIds.has(entry.id));
  const openToTeams = teams.filter((entry) => !teamIds.has(entry.id));
  const toggle = (id: string) =>
    setTicked((current) =>
      current.includes(id) ? current.filter((entry) => entry !== id) : [...current, id],
    );

  async function submit() {
    setError("");
    try {
      for (const id of ticked) {
        await give.mutateAsync(
          openToMembers.some((entry) => entry.id === id) ? { memberId: id } : { subjectTeamId: id },
        );
      }
      setTicked([]);
      onOpenChange(false);
    } catch (refusal) {
      setError(failure(refusal) || t`Could not give access. Try again.`);
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[85vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>
            <Trans>Give access</Trans>
          </DialogTitle>
          <DialogDescription>
            {what === "project"
              ? t`Pick the people and teams that should see this private project.`
              : t`Pick the people and teams that should see this private team.`}
            {` `}
            <Trans>
              A team's grant opens what it names to that team's runs, not to its members.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        <div className="grid gap-4">
          {openToMembers.length > 0 && (
            <fieldset className="grid gap-1.5">
              <legend className="text-sm font-medium">
                <Trans>People</Trans>
              </legend>
              {openToMembers.map((entry) => (
                <label key={entry.id} className="flex items-center gap-2 text-sm">
                  <input
                    type="checkbox"
                    checked={ticked.includes(entry.id)}
                    onChange={() => toggle(entry.id)}
                  />
                  {entry.name}
                  {suggested.has(entry.id) && (
                    <span className="text-xs text-muted-foreground">
                      <Trans>answers for a team here</Trans>
                    </span>
                  )}
                </label>
              ))}
            </fieldset>
          )}
          {openToTeams.length > 0 && (
            <fieldset className="grid gap-1.5">
              <legend className="text-sm font-medium">
                <Trans>Teams</Trans>
              </legend>
              {openToTeams.map((entry) => (
                <label key={entry.id} className="flex items-center gap-2 text-sm">
                  <input
                    type="checkbox"
                    checked={ticked.includes(entry.id)}
                    onChange={() => toggle(entry.id)}
                  />
                  {entry.name}
                </label>
              ))}
            </fieldset>
          )}
          {openToMembers.length === 0 && openToTeams.length === 0 && (
            <p className="text-sm text-muted-foreground">
              <Trans>Everyone who could be given access already has it.</Trans>
            </p>
          )}
          {error && (
            <p role="alert" className="text-sm text-status-failed">
              {error}
            </p>
          )}
        </div>
        <DialogFooter>
          <DialogClose render={<Button variant="ghost" />}>
            <Trans>Cancel</Trans>
          </DialogClose>
          <Button disabled={ticked.length === 0 || give.isPending} onClick={() => void submit()}>
            <Trans>Give access</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
