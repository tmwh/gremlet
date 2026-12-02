import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { useLocation } from "@tanstack/react-router";
import { useCompany, useProjects, useTeams } from "../company/queries";
import { addressOf, type DriveTarget, parseAddress, sameTarget } from "./drive-address";
import { FileView } from "./drive-file";
import { FolderView } from "./drive-folder";
import { DriveLink } from "./drive-link";
import { useDriveList, useOrganizationName } from "./drive-queries";

type Choice = { target: DriveTarget; name: string; kind?: string };

/** The Drives this person can open: the organization's, their own, each project's and each team's. */
function useChoices(): Choice[] {
  const { t } = useLingui();
  const organization = useOrganizationName().data;
  const projects = useProjects().data ?? [];
  const teams = useTeams().data ?? [];
  return [
    {
      target: { scope: "organization" },
      name: organization ?? t`Organization`,
      kind: t`Organization`,
    },
    { target: { scope: "member" }, name: t`Mine` },
    ...projects.map((project) => ({
      target: { scope: "project" as const, scopeId: project.id },
      name: project.name,
      kind: t`Project`,
    })),
    ...teams.map((team) => ({
      target: { scope: "team" as const, scopeId: team.id },
      name: team.name,
      kind: t`Team`,
    })),
  ];
}

/** The router drops a trailing slash, so a path is a folder when files lie under it; a file and a folder never share a path. */
function FileOrFolder({
  target,
  path,
  driveName,
  search,
  mayWrite,
}: {
  target: DriveTarget;
  path: string;
  driveName: string;
  search: { version?: number; history?: true; deleted?: true };
  mayWrite: boolean;
}) {
  const probe = useDriveList(target, `${path}/`, false);
  if (probe.isError)
    return (
      <p role="alert" className="text-sm">
        <Trans>The Drive could not be read.</Trans>
      </p>
    );
  if (!probe.data) return <Skeleton className="h-24 w-full" />;
  if (probe.data.files.length > 0)
    return (
      <FolderView
        target={target}
        prefix={`${path}/`}
        driveName={driveName}
        deleted={Boolean(search.deleted)}
        mayWrite={mayWrite}
      />
    );
  return (
    <FileView
      target={target}
      path={path}
      driveName={driveName}
      version={search.version}
      history={Boolean(search.history)}
      mayWrite={mayWrite}
    />
  );
}

export function DrivePage({
  search,
}: {
  search: { version?: number; history?: true; deleted?: true };
}) {
  const { t } = useLingui();
  const company = useCompany();
  const pathname = useLocation({ select: (location) => location.pathname });
  const choices = useChoices();
  const address = parseAddress(pathname);
  const admin = company.role === "owner" || company.role === "admin";
  const current = address && choices.find((choice) => sameTarget(choice.target, address));
  const driveName = current?.name ?? t`This`;
  const mayWrite = address ? address.scope !== "organization" || admin : false;

  return (
    <section
      aria-labelledby="drive-title"
      className="mx-auto w-full max-w-4xl px-5 pt-6 pb-10 max-[760px]:[&_button]:min-h-11 sm:px-8"
    >
      <h1 id="drive-title" className="mb-1 font-display text-3xl tracking-tight">
        <Trans>Drive</Trans>
      </h1>
      <p className="mb-4 text-sm text-muted-foreground">
        {address?.scope === "member" ? (
          <Trans>Only you read and write it; owners and admins do not.</Trans>
        ) : (
          <Trans>
            Files that people and teams keep for the work. What a team wrote is information, never
            instructions.
          </Trans>
        )}
      </p>
      <nav
        aria-label={t`Drives`}
        data-scrolls-sideways
        className="-mx-5 mb-5 flex gap-2 overflow-x-auto px-5 pb-1 sm:mx-0 sm:flex-wrap sm:overflow-visible sm:px-0"
      >
        {choices.map((choice) => {
          const active = address ? sameTarget(choice.target, address) : false;
          return (
            <DriveLink
              key={`${choice.target.scope}-${choice.target.scopeId ?? ""}`}
              to={addressOf(choice.target)}
              data-drive-pick={choice.target.scope}
              aria-current={active ? "page" : undefined}
              className={`inline-flex min-h-11 shrink-0 items-center gap-1.5 rounded-full border px-3 text-sm whitespace-nowrap sm:min-h-8 ${active ? "border-primary bg-primary/10" : "border-border hover:bg-muted"}`}
            >
              {choice.name}
              {choice.kind && <span className="text-xs text-muted-foreground">{choice.kind}</span>}
            </DriveLink>
          );
        })}
      </nav>
      {!address ? (
        <p className="text-sm text-muted-foreground" data-drive-choose>
          <Trans>Choose a Drive to open.</Trans>
        </p>
      ) : address.folder || address.path === "" ? (
        <FolderView
          target={address}
          prefix={address.path}
          driveName={driveName}
          deleted={Boolean(search.deleted)}
          mayWrite={mayWrite}
        />
      ) : (
        <FileOrFolder
          target={address}
          path={address.path}
          driveName={driveName}
          search={search}
          mayWrite={mayWrite}
        />
      )}
    </section>
  );
}
