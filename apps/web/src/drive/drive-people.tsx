import { useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { useContext } from "react";
import { ApiSessionContext } from "../api-session";
import { useTeams } from "../company/queries";
import { useMembers } from "../issue-view/queries";
import type { DriveAuthor, Provenance } from "./drive-model";
import { useRunIssue } from "./drive-queries";

/** The name of whoever wrote: a person, or an agent of a team, with the run's issue when a run wrote it. */
export function useWho() {
  const { t } = useLingui();
  const members = useMembers().data ?? [];
  const teams = useTeams().data ?? [];
  const session = useContext(ApiSessionContext);
  const person = (id: string) =>
    id === session?.memberId
      ? t`You`
      : (members.find((member) => member.id === id)?.name ?? t`A member`);
  return (author: DriveAuthor) => {
    if (!author.team_id) return person(author.member_id);
    const team = teams.find((entry) => entry.id === author.team_id);
    const agent = team?.agents.find((entry) => entry.handle === author.agent)?.name ?? author.agent;
    return t`${agent ?? t`An agent`} of ${team?.name ?? t`a team`}`;
  };
}

export function useWhen() {
  const { i18n } = useLingui();
  return (iso: string) =>
    i18n.date(new Date(iso), { weekday: "short", hour: "2-digit", minute: "2-digit" });
}

/** Who wrote, in which run's issue, and when: "Rivet of Core team · GRM-142 · Mon 17:43". */
export function AuthorLine({ author, at }: { author: DriveAuthor; at: string }) {
  const who = useWho();
  const when = useWhen();
  const issue = useRunIssue(author.run_id).data;
  return (
    <>
      {who(author)}
      {issue && (
        <>
          {" · "}
          <Link
            to="/issues"
            search={{ issue }}
            className="font-mono text-link underline-offset-4 hover:underline"
          >
            {issue}
          </Link>
        </>
      )}
      {" · "}
      {when(at)}
    </>
  );
}

/** Text a team or an outside source wrote is marked; a person's or the reader's own team's is not. */
export function ProvenanceMark({ provenance }: { provenance: Provenance }) {
  const { t } = useLingui();
  const words: Partial<Record<Provenance, string>> = {
    other_team: t`Written by another team`,
    outside: t`From outside the organization`,
    github: t`From GitHub`,
    repository: t`From the repository`,
  };
  const text = words[provenance];
  if (!text) return null;
  return (
    <span
      className="rounded-full border border-border px-2 py-0.5 text-xs text-muted-foreground"
      data-provenance={provenance}
    >
      {text}
    </span>
  );
}
