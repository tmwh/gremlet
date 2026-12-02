import type { components } from "@gremlet/api-client";
import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { Input } from "@gremlet/ui/components/input";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useContext, useId, useState } from "react";
import { toast } from "sonner";
import { ApiSessionContext } from "../api-session";
import { result, useCompany } from "../company/queries";
import { useWebAuth } from "../web-auth";

type Schemas = components["schemas"];
export type Member = Schemas["Member"];
export type Responsibilities = Schemas["MemberResponsibilities"];

/** The organization the reader is in, by the name the session returned. */
export function useOrganizationName() {
  const auth = useWebAuth();
  const session = useContext(ApiSessionContext);
  const state = auth?.state;
  const organizations = state?.kind === "signed-in" ? state.info.organizations : [];
  return organizations.find((entry) => entry.id === session?.organizationId)?.name ?? "";
}

/** The lists a deactivation, a reactivation or a revocation changes. */
export function useRefreshMembers() {
  const company = useCompany();
  const cache = useQueryClient();
  return () => {
    for (const key of ["members", "members-deactivated", "responsibilities"])
      void cache.invalidateQueries({ queryKey: company.key(key) });
  };
}

const dialogClass = "max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-lg [&>*]:min-w-0";

/** How many things still name a deactivated person: what "Left to hand over" counts. */
export function handedOver(items: Responsibilities) {
  return (
    items.teams.length +
    items.reporting_teams.length +
    items.issues.length +
    Number(items.live_runs) +
    items.personal_workers.length +
    items.hiring_policies.length +
    items.approvals.length
  );
}

export function useResponsibilities(memberId: string, enabled: boolean) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("responsibilities", memberId),
    enabled: Boolean(company.scope) && enabled,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/members/{member_id}/responsibilities", {
          params: { header, path: { member_id: memberId } },
          signal,
          cache: "no-store",
        }),
      );
    },
  });
}

/** One line per kind of thing that names a person, each a link to where it is handed over. */
export function ResponsibilitiesLines({ items }: { items: Responsibilities }) {
  const { t } = useLingui();
  const teamLink = (id: string, name: string) => (
    <Link
      to="/teams/$teamId"
      params={{ teamId: id }}
      search={{ tab: "settings" }}
      className="text-link underline-offset-4 hover:underline"
    >
      {name}
    </Link>
  );
  return (
    <ul className="space-y-1 text-sm">
      {items.teams.length > 0 && (
        <li>
          <Trans>Responsible for</Trans>{" "}
          {items.teams.map((team, index) => (
            <span key={team.id}>
              {index > 0 && ", "}
              {teamLink(team.id, team.name)}
            </span>
          ))}
        </li>
      )}
      {items.reporting_teams.length > 0 && (
        <li>
          <Trans>Reported to by</Trans>{" "}
          {items.reporting_teams.map((team, index) => (
            <span key={team.id}>
              {index > 0 && ", "}
              {teamLink(team.id, team.name)}
            </span>
          ))}
        </li>
      )}
      {items.issues.length > 0 && (
        <li>
          <Link to="/issues" className="text-link underline-offset-4 hover:underline">
            <Plural value={items.issues.length} one="# open issue" other="# open issues" />
          </Link>{" "}
          {items.issues.map((issue, index) => (
            <span key={issue.id}>
              {index > 0 && ", "}
              <Link
                to="/issues"
                search={{ issue: issue.id }}
                className="text-link underline-offset-4 hover:underline"
              >
                {issue.title}
              </Link>
            </span>
          ))}
        </li>
      )}
      {items.live_runs > 0 && (
        <li>
          <Plural value={Number(items.live_runs)} one="A run is going" other="# runs are going" />
          <Trans>. Each finishes the attempt it is in.</Trans>
        </li>
      )}
      {items.personal_workers.length > 0 && (
        <li>
          <Trans>Personal workers</Trans>{" "}
          {items.personal_workers.map((worker, index) => (
            <span key={worker.id}>
              {index > 0 && ", "}
              <Link
                to="/workers/$workerId"
                params={{ workerId: worker.id }}
                className="text-link underline-offset-4 hover:underline"
              >
                {worker.name}
              </Link>
            </span>
          ))}
        </li>
      )}
      {items.hiring_policies.length > 0 && (
        <li>
          <Link to="/settings/hiring" className="text-link underline-offset-4 hover:underline">
            <Plural
              value={items.hiring_policies.length}
              one="A hiring policy names the person as its approver"
              other="# hiring policies name the person as their approver"
            />
          </Link>
        </li>
      )}
      {items.approvals.length > 0 && (
        <li>
          <Link to="/settings/approvals" className="text-link underline-offset-4 hover:underline">
            <Plural
              value={items.approvals.length}
              one="An approval waits on the person"
              other="# approvals wait on the person"
            />
          </Link>
        </li>
      )}
      {handedOver(items) === 0 && (
        <li>
          <Trans>Nothing: no team, no open issue, no run, no worker and no approvals.</Trans>
        </li>
      )}
      <li className="text-muted-foreground text-xs">
        {t`Choose someone else where it is handed over: team settings, the issue, the worker, the hiring policy.`}
      </li>
    </ul>
  );
}

type Action = { kind: "open"; member: Member } | { kind: "closed" };

export function useMemberAction() {
  const [action, setAction] = useState<Action>({ kind: "closed" });
  return {
    open: (member: Member) => setAction({ kind: "open", member }),
    close: () => setAction({ kind: "closed" }),
    member: action.kind === "open" ? action.member : undefined,
  };
}

/** Deactivate a person: what they are responsible for before, and what is left afterwards. */
export function DeactivateDialog({ member, onClose }: { member: Member; onClose: () => void }) {
  const { t } = useLingui();
  const company = useCompany();
  const organization = useOrganizationName();
  const refresh = useRefreshMembers();
  const _session = useContext(ApiSessionContext);
  const duties = useResponsibilities(member.id, true);
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState("");
  const [done, setDone] = useState<Responsibilities>();

  async function deactivate() {
    if (busy) return;
    setBusy(true);
    setRefusal("");
    const { client, header } = company.request();
    try {
      const { data, response } = await client.POST("/v1/members/deactivate", {
        params: { header },
        body: { member_id: member.id },
        cache: "no-store",
      });
      if (!response.ok || !data) {
        setRefusal(
          response.status === 409
            ? t`${organization} would be left without an owner. Make someone else an owner first.`
            : t`Could not deactivate ${member.name}. Try again.`,
        );
        return;
      }
      setDone(data.responsibilities);
      refresh();
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className={dialogClass} data-dialog="member-deactivate">
        <DialogHeader>
          <DialogTitle>
            {done ? (
              <Trans>{member.name} is deactivated</Trans>
            ) : (
              <Trans>Deactivate {member.name}?</Trans>
            )}
          </DialogTitle>
          <DialogDescription>
            {done ? (
              <Trans>
                {member.name} can no longer use {organization}, and the tokens, connected apps and
                CLI sign-ins of {member.name} are revoked.
              </Trans>
            ) : (
              <Trans>
                {member.name} can no longer sign in to {organization} or act in it, from the next
                request. The personal access tokens, connected apps and CLI sign-ins of{" "}
                {member.name} are revoked, and reactivating does not bring them back. Nothing is
                deleted.
              </Trans>
            )}
          </DialogDescription>
        </DialogHeader>

        {done ? (
          <div className="space-y-2">
            <h3 className="text-sm font-medium">
              <Trans>Left to hand over</Trans>
            </h3>
            <ResponsibilitiesLines items={done} />
          </div>
        ) : (
          <div className="space-y-3">
            <h3 className="text-sm font-medium">
              <Trans>What {member.name} is responsible for</Trans>
            </h3>
            {duties.isPending && (
              <p role="status" className="text-sm text-muted-foreground">
                <Trans>Reading what {member.name} is responsible for…</Trans>
              </p>
            )}
            {duties.isError && (
              <p className="text-sm text-muted-foreground">
                <Trans>Could not read it. You get the list after deactivating.</Trans>
              </p>
            )}
            {duties.data && <ResponsibilitiesLines items={duties.data} />}
            <p className="text-sm text-muted-foreground">
              <Trans>
                Deactivating hands none of it over. A run that is going finishes. An issue{" "}
                {member.name} is responsible for is then held, and says why, until someone else is
                responsible for it. You get this list again afterwards.
              </Trans>
            </p>
          </div>
        )}

        {refusal && (
          <p role="alert" className="text-sm text-destructive">
            {refusal}
          </p>
        )}

        <DialogFooter>
          {done ? (
            <Button type="button" onClick={onClose}>
              <Trans>Done</Trans>
            </Button>
          ) : (
            <>
              <DialogClose render={<Button type="button" variant="outline" />}>
                <Trans>Cancel</Trans>
              </DialogClose>
              <Button type="button" variant="destructive" disabled={busy} onClick={deactivate}>
                <Trans>Deactivate {member.name}</Trans>
              </Button>
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** Reactivate a person, and say what stays as it is. */
export function ReactivateDialog({ member, onClose }: { member: Member; onClose: () => void }) {
  const { t } = useLingui();
  const company = useCompany();
  const organization = useOrganizationName();
  const refresh = useRefreshMembers();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function reactivate() {
    if (busy) return;
    setBusy(true);
    setError("");
    const { client, header } = company.request();
    try {
      const { response } = await client.POST("/v1/members/reactivate", {
        params: { header },
        body: { member_id: member.id },
        cache: "no-store",
      });
      if (!response.ok) {
        setError(t`Could not reactivate ${member.name}. Try again.`);
        return;
      }
      toast.success(t`${member.name} can sign in again.`);
      refresh();
      onClose();
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className={dialogClass} data-dialog="member-reactivate">
        <DialogHeader>
          <DialogTitle>
            <Trans>Reactivate {member.name}?</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              {member.name} can sign in to {organization} again, as{" "}
              {member.role === "member"
                ? "a member"
                : member.role === "admin"
                  ? "an admin"
                  : "an owner"}
              . The tokens, connected apps and CLI sign-ins that were revoked stay revoked:{" "}
              {member.name} signs in again and makes new ones. The issues that are held because{" "}
              {member.name} was deactivated start again where {member.name} is still the responsible
              member. An issue that was given to someone else stays as it is.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <DialogClose render={<Button type="button" variant="outline" />}>
            <Trans>Cancel</Trans>
          </DialogClose>
          <Button type="button" disabled={busy} onClick={reactivate}>
            <Trans>Reactivate {member.name}</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** End a person's tokens and connected apps, which does not end their browser sessions. */
export function RevokeCredentialsDialog({
  member,
  onClose,
}: {
  member: Member;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const company = useCompany();
  const organization = useOrganizationName();
  const refresh = useRefreshMembers();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function revoke() {
    if (busy) return;
    setBusy(true);
    setError("");
    const { client, header } = company.request();
    try {
      const { response } = await client.POST("/v1/members/revoke-credentials", {
        params: { header },
        body: { member_id: member.id },
        cache: "no-store",
      });
      if (!response.ok) {
        setError(t`Could not revoke them. Try again.`);
        return;
      }
      toast.success(t`The tokens and connected apps of ${member.name} are revoked.`);
      refresh();
      onClose();
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className={dialogClass} data-dialog="member-revoke">
        <DialogHeader>
          <DialogTitle>
            <Trans>Revoke the tokens and connected apps of {member.name}?</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              Every personal access token, connected app and CLI sign-in of {member.name} in{" "}
              {organization} is refused at its next request. It does not sign {member.name} out of a
              browser, and the role and the work stay.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <DialogClose render={<Button type="button" variant="outline" />}>
            <Trans>Cancel</Trans>
          </DialogClose>
          <Button type="button" variant="destructive" disabled={busy} onClick={revoke}>
            <Trans>Revoke</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** A reset-password link, asked for and shown once: the platform keeps only its hash. */
export function ResetLinkDialog({
  member,
  origin,
  onClose,
}: {
  member: Member;
  origin: string;
  onClose: () => void;
}) {
  const { i18n, t } = useLingui();
  const company = useCompany();
  const _organization = useOrganizationName();
  const _refresh = useRefreshMembers();
  const fieldId = useId();
  const [busy, setBusy] = useState(false);
  const [made, setMade] = useState<Schemas["PasswordResetLink"]>();
  const [refusal, setRefusal] = useState<{ forbidden: boolean; words: string }>();

  const link = made ? new URL(made.path, origin).toString() : undefined;
  const until = made
    ? i18n.date(new Date(made.expires_at), { hour: "2-digit", minute: "2-digit" })
    : "";

  async function make() {
    if (busy) return;
    setBusy(true);
    setRefusal(undefined);
    const { client, header } = company.request();
    try {
      const { data, response } = await client.POST("/v1/members/password-reset", {
        params: { header },
        body: { member_id: member.id },
        cache: "no-store",
      });
      if (!response.ok || !data) {
        setRefusal(
          response.status === 403
            ? { forbidden: true, words: t`A link cannot be made here.` }
            : { forbidden: false, words: t`Could not make the link. Try again.` },
        );
        return;
      }
      setMade(data);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className={dialogClass} data-dialog="reset-link">
        <DialogHeader>
          <DialogTitle>
            {made ? (
              <Trans>Reset-password link for {member.name}</Trans>
            ) : (
              <Trans>Make a reset-password link for {member.name}?</Trans>
            )}
          </DialogTitle>
          <DialogDescription>
            {made ? (
              <Trans>
                Shown only now. It works once, until {until}. Give it to {member.name} yourself,
                over a channel you trust: whoever opens it sets the password. If it is lost, make
                another; that ends this one.
              </Trans>
            ) : (
              <Trans>
                Whoever opens the link sets a new password for the account of {member.name}. It
                works once and for one hour. Nothing is sent: you give {member.name} the link.
                Making another ends the one before.
              </Trans>
            )}
          </DialogDescription>
        </DialogHeader>

        {made && link ? (
          <div className="flex gap-2">
            <Input id={fieldId} aria-label={t`Reset-password link`} value={link} readOnly />
            <Button
              type="button"
              variant="outline"
              onClick={() => void navigator.clipboard?.writeText(link)}
            >
              <Trans>Copy</Trans>
            </Button>
          </div>
        ) : (
          refusal && (
            <p role="alert" className="text-sm text-destructive">
              {refusal.forbidden ? (
                <Trans>
                  A link cannot be made here. {member.name} also belongs to another organization on
                  this instance, and you are not an owner or admin of it. The password is the
                  account's, in every organization.
                </Trans>
              ) : (
                refusal.words
              )}
            </p>
          )
        )}

        <DialogFooter>
          {made ? (
            <Button type="button" onClick={onClose}>
              <Trans>Done</Trans>
            </Button>
          ) : (
            <>
              <DialogClose render={<Button type="button" variant="outline" />}>
                <Trans>Cancel</Trans>
              </DialogClose>
              <Button type="button" disabled={busy || refusal?.forbidden === true} onClick={make}>
                <Trans>Make a link</Trans>
              </Button>
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
