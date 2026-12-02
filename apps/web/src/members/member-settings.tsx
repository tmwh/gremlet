import type { components } from "@gremlet/api-client";
import { Avatar, AvatarFallback } from "@gremlet/ui/components/avatar";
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
import { Label } from "@gremlet/ui/components/label";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useContext, useId, useState } from "react";
import { toast } from "sonner";
import { ApiSessionContext } from "../api-session";
import { result, useCompany, useTeams } from "../company/queries";
import {
  DeactivateDialog,
  handedOver,
  type Member,
  ReactivateDialog,
  ResetLinkDialog,
  type Responsibilities,
  ResponsibilitiesLines,
  RevokeCredentialsDialog,
  useOrganizationName,
  useResponsibilities,
} from "./member-dialogs";

type Role = components["schemas"]["Role"];

const selectClass =
  "h-8 rounded-lg border border-input bg-transparent px-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";

type Acting = "revoke" | "reset" | "deactivate" | "reactivate" | "duties";

export function MemberSettings() {
  const { i18n, t } = useLingui();
  const company = useCompany();
  const session = useContext(ApiSessionContext);
  const queryClient = useQueryClient();
  const headingId = useId();
  const roleId = useId();
  const emailId = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [link, setLink] = useState<string>();
  const [acting, setActing] = useState<{ member: Member; what: Acting }>();
  const manages = company.role === "owner" || company.role === "admin";
  const roles: [Role, string][] = [
    ["member", t`Member`],
    ["admin", t`Admin`],
    ...(company.role === "owner" ? [["owner", t`Owner`] as [Role, string]] : []),
  ];
  const membersKey = company.key("members");
  const invitationsKey = company.key("invitations");
  const members = useQuery({
    queryKey: membersKey,
    enabled: company.scope !== null,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(await client.GET("/v1/members", { params: { header }, signal })).items;
    },
  });
  const teams = useTeams();
  const invitations = useQuery({
    queryKey: invitationsKey,
    enabled: company.scope !== null && manages,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/invitations", { params: { header }, signal, cache: "no-store" }),
      ).items;
    },
  });
  if (!company.scope || !session) return null;

  async function run(action: () => Promise<{ response: Response }>, failure: string) {
    if (busy) return false;
    setBusy(true);
    setError("");
    try {
      const { response } = await action();
      if (!response.ok) throw new Error();
      return true;
    } catch {
      setError(failure);
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function changeRole(member: Member, role: Role) {
    const { client, header } = company.request();
    const ok = await run(
      () =>
        client.POST("/v1/members/{member_id}", {
          params: { header, path: { member_id: member.id } },
          body: { role },
        }),
      t`Could not change the role.`,
    );
    if (ok) toast.success(t`${member.name} is ${roleWord(role)} now.`);
    void queryClient.invalidateQueries({ queryKey: membersKey, exact: true });
  }

  async function invite(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const fields = new FormData(form);
    const email = String(fields.get("email") ?? "").trim();
    const { client, header } = company.request();
    let created: components["schemas"]["InvitationCreated"] | undefined;
    const ok = await run(async () => {
      const reply = await client.POST("/v1/invitations", {
        params: { header },
        body: { role: String(fields.get("role")) as Role, email: email || null },
        cache: "no-store",
      });
      created = reply.data;
      return reply;
    }, t`Could not make the invitation. Check the email address.`);
    if (!ok || !created) return;
    setLink(new URL(created.path, session?.origin).toString());
    form.reset();
    void queryClient.invalidateQueries({ queryKey: invitationsKey, exact: true });
  }

  async function revoke(invitationId: string) {
    const { client, header } = company.request();
    await run(
      () =>
        client.POST("/v1/invitations/{invitation_id}/revoke", {
          params: { header, path: { invitation_id: invitationId } },
          body: {},
        }),
      t`Could not revoke the invitation.`,
    );
    void queryClient.invalidateQueries({ queryKey: invitationsKey, exact: true });
  }

  const roleLabel = (role: Role) => roles.find(([value]) => value === role)?.[1] ?? t`Owner`;
  const roleWord = (role: Role) =>
    role === "owner" ? t`an owner` : role === "admin" ? t`an admin` : t`a member`;
  const teamsOf = (member: Member) =>
    (teams.data ?? []).filter((team) => team.responsible_member_id === member.id);
  const mayActOn = (member: Member) =>
    manages &&
    member.id !== session.memberId &&
    (member.role !== "owner" || company.role === "owner");

  return (
    <div className="space-y-5">
      <section
        aria-labelledby={headingId}
        className="space-y-5 rounded-xl border bg-card p-4 sm:p-5"
      >
        <header className="max-w-prose space-y-1">
          <h2 id={headingId} className="font-display text-2xl tracking-tight">
            <Trans>Members</Trans>
          </h2>
          <p className="text-sm text-muted-foreground">
            <Trans>
              Owners and admins invite people and change roles. Only an owner makes an owner, and
              nobody changes their own role.
            </Trans>
          </p>
        </header>

        {members.isError && (
          <p role="alert" className="text-sm text-destructive">
            <Trans>Could not load the members.</Trans>
          </p>
        )}
        <ul aria-label={t`People`} className="divide-y rounded-lg border">
          {members.data?.map((member) => {
            const editable = mayActOn(member);
            const responsible = teamsOf(member);
            return (
              <li
                key={member.id}
                data-member={member.id}
                className="flex flex-wrap items-center gap-3 px-3 py-2"
              >
                <Avatar size="sm" aria-hidden>
                  <AvatarFallback>{initials(member.name)}</AvatarFallback>
                </Avatar>
                <span className="flex min-w-40 flex-1 flex-col">
                  <span className="text-sm">
                    {member.name}
                    {member.id === session.memberId && (
                      <span className="ml-2 text-xs text-muted-foreground">
                        <Trans>You</Trans>
                      </span>
                    )}
                  </span>
                  {member.email && (
                    <span className="text-xs text-muted-foreground" data-member-email>
                      {member.email}
                    </span>
                  )}
                  {responsible.length > 0 && (
                    <span className="text-xs text-muted-foreground" data-responsible-for>
                      <Trans>Responsible for</Trans>{" "}
                      {responsible.map((team) => team.name).join(", ")}
                    </span>
                  )}
                </span>
                {editable ? (
                  <select
                    aria-label={t`Role of ${member.name}`}
                    className={selectClass}
                    value={member.role}
                    disabled={busy}
                    onChange={(event) => void changeRole(member, event.target.value as Role)}
                  >
                    {roles.map(([value, label]) => (
                      <option key={value} value={value}>
                        {label}
                      </option>
                    ))}
                  </select>
                ) : (
                  <span
                    className="text-sm text-muted-foreground"
                    title={
                      member.id === session.memberId
                        ? t`Nobody changes their own role`
                        : member.role === "owner"
                          ? t`Only an owner changes an owner's role`
                          : undefined
                    }
                  >
                    {roleLabel(member.role)}
                  </span>
                )}
                {mayActOn(member) && (
                  <span className="flex w-full flex-wrap gap-2 sm:w-auto">
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      className="max-sm:min-h-11 max-sm:flex-1"
                      onClick={() => setActing({ member, what: "revoke" })}
                    >
                      <Trans>Revoke tokens and connected apps</Trans>
                    </Button>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      className="max-sm:min-h-11 max-sm:flex-1"
                      onClick={() => setActing({ member, what: "reset" })}
                    >
                      <Trans>Make a reset-password link</Trans>
                    </Button>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      className="max-sm:min-h-11 max-sm:flex-1"
                      onClick={() => setActing({ member, what: "deactivate" })}
                    >
                      <Trans>Deactivate…</Trans>
                    </Button>
                  </span>
                )}
              </li>
            );
          })}
        </ul>
      </section>

      {manages && <DeactivatedBlock onOpen={(member, what) => setActing({ member, what })} />}

      <section
        aria-labelledby={`${headingId}-invite`}
        className="rounded-xl border bg-card p-4 sm:p-5"
      >
        <div className="space-y-5">
          <header className="max-w-prose space-y-1">
            <h2 id={`${headingId}-invite`} className="font-display text-2xl tracking-tight">
              <Trans>Invite by link</Trans>
            </h2>
            <p className="text-sm text-muted-foreground">
              <Trans>
                The link works once and lasts 7 days. With an email, only that address can accept
                it. Nothing is sent: give the person the link.
              </Trans>
            </p>
          </header>

          {manages && (
            <form onSubmit={invite} className="space-y-3">
              <div className="flex flex-wrap items-end gap-3">
                <div className="space-y-1">
                  <Label htmlFor={roleId}>
                    <Trans>Role</Trans>
                  </Label>
                  <select id={roleId} name="role" className={selectClass} defaultValue="member">
                    {roles.map(([value, label]) => (
                      <option key={value} value={value}>
                        {label}
                      </option>
                    ))}
                  </select>
                </div>
                <div className="min-w-56 flex-1 space-y-1">
                  <Label htmlFor={emailId}>
                    <Trans>Email (optional)</Trans>
                  </Label>
                  <Input id={emailId} name="email" type="email" />
                </div>
                <Button type="submit" size="sm" disabled={busy}>
                  <Trans>Make a link</Trans>
                </Button>
              </div>
              {link && (
                <div className="space-y-1">
                  <div className="flex gap-2">
                    <Input aria-label={t`Invitation link`} value={link} readOnly />
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={() => void navigator.clipboard?.writeText(link)}
                    >
                      <Trans>Copy</Trans>
                    </Button>
                  </div>
                  <p className="text-xs text-muted-foreground">
                    <Trans>
                      Shown only now. If it is lost, revoke the invitation and make another.
                    </Trans>
                  </p>
                </div>
              )}
            </form>
          )}

          {manages && invitations.data && invitations.data.length > 0 && (
            <div className="space-y-2">
              <h3 className="font-medium">
                <Trans>Pending invitations</Trans>
              </h3>
              <ul className="divide-y rounded-lg border">
                {invitations.data.map((invitation) => (
                  <li key={invitation.id} className="flex flex-wrap items-center gap-3 px-3 py-2">
                    <span className="flex min-w-0 flex-1 flex-col">
                      <span className="text-sm">
                        {roleLabel(invitation.role)}
                        {invitation.email
                          ? ` · ${invitation.email}`
                          : ` · ${t`anyone with the link`}`}
                      </span>
                      <span className="text-xs text-muted-foreground">
                        {t`works until ${i18n.date(new Date(invitation.expires_at), { day: "numeric", month: "short" })}`}
                      </span>
                    </span>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={busy}
                      onClick={() => void revoke(invitation.id)}
                    >
                      <Trans>Revoke</Trans>
                    </Button>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      </section>

      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}

      {acting?.what === "deactivate" && (
        <DeactivateDialog member={acting.member} onClose={() => setActing(undefined)} />
      )}
      {acting?.what === "reactivate" && (
        <ReactivateDialog member={acting.member} onClose={() => setActing(undefined)} />
      )}
      {acting?.what === "revoke" && (
        <RevokeCredentialsDialog member={acting.member} onClose={() => setActing(undefined)} />
      )}
      {acting?.what === "reset" && (
        <ResetLinkDialog
          member={acting.member}
          origin={session.origin}
          onClose={() => setActing(undefined)}
        />
      )}
      {acting?.what === "duties" && (
        <DutiesDialog member={acting.member} onClose={() => setActing(undefined)} />
      )}
    </div>
  );
}

/** The people who cannot sign in, what they left behind, and the way back. */
function DeactivatedBlock({ onOpen }: { onOpen: (member: Member, what: Acting) => void }) {
  const { i18n, t } = useLingui();
  const company = useCompany();
  const organization = useOrganizationName();
  const headingId = useId();
  const members = useQuery({
    queryKey: company.key("members-deactivated"),
    enabled: company.scope !== null,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/members", {
          params: { header, query: { include_deactivated: true } },
          signal,
          cache: "no-store",
        }),
      ).items.filter((member) => member.deactivated_at);
    },
  });
  const deactivated = members.data ?? [];
  const duties = useQuery({
    queryKey: company.key("responsibilities", "deactivated"),
    enabled: deactivated.length > 0,
    retry: false,
    queryFn: async () => {
      const { client, header } = company.request();
      const answers = await Promise.all(
        deactivated.map((member) =>
          client.GET("/v1/members/{member_id}/responsibilities", {
            params: { header, path: { member_id: member.id } },
            cache: "no-store",
          }),
        ),
      );
      return answers.map((answer) => result(answer));
    },
  });
  if (deactivated.length === 0) return null;
  return (
    <section
      aria-labelledby={headingId}
      className="space-y-3 rounded-xl border bg-card p-4 sm:p-5"
      data-block="deactivated"
    >
      <header className="max-w-prose space-y-1">
        <h2 id={headingId} className="font-display text-2xl tracking-tight">
          <Trans>Deactivated</Trans>
        </h2>
        <p className="text-sm text-muted-foreground">
          <Trans>
            They cannot sign in to {organization} or act in it. Nothing of theirs is deleted.
          </Trans>
        </p>
      </header>
      <ul aria-label={t`Deactivated people`} className="divide-y rounded-lg border">
        {deactivated.map((member, index) => {
          const items: Responsibilities | undefined = duties.data?.[index];
          return (
            <li
              key={member.id}
              data-member={member.id}
              data-deactivated
              className="flex flex-wrap items-center gap-3 px-3 py-2 text-muted-foreground"
            >
              <span className="flex min-w-0 flex-1 flex-col">
                <span className="text-sm">{member.name}</span>
                <span className="text-xs">
                  {[
                    member.email,
                    t`Member`,
                    member.deactivated_at
                      ? t`deactivated ${i18n.date(new Date(member.deactivated_at), { day: "numeric", month: "short" })}`
                      : "",
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
              </span>
              {items && handedOver(items) > 0 && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => onOpen(member, "duties")}
                >
                  <Plural
                    value={handedOver(items)}
                    one="Left to hand over: #"
                    other="Left to hand over: #"
                  />
                </Button>
              )}
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => onOpen(member, "reactivate")}
              >
                <Trans>Reactivate</Trans>
              </Button>
            </li>
          );
        })}
      </ul>
      {duties.isError && (
        <p role="alert" className="text-sm text-destructive">
          <Trans>Could not read what is left to hand over.</Trans>
        </p>
      )}
    </section>
  );
}

/** What a deactivated person still has their name on, opened from their row. */
function DutiesDialog({ member, onClose }: { member: Member; onClose: () => void }) {
  const duties = useResponsibilities(member.id, true);
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-lg [&>*]:min-w-0">
        <DialogHeader>
          <DialogTitle>
            <Trans>Left to hand over</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>What {member.name} still has their name on.</Trans>
          </DialogDescription>
        </DialogHeader>
        {duties.isPending && (
          <p role="status" className="text-sm text-muted-foreground">
            <Trans>Reading what {member.name} is responsible for…</Trans>
          </p>
        )}
        {duties.isError && (
          <p role="alert" className="text-sm text-destructive">
            <Trans>Could not read it.</Trans>
          </p>
        )}
        {duties.data && <ResponsibilitiesLines items={duties.data} />}
        <DialogFooter>
          <DialogClose render={<Button type="button" variant="outline" />}>
            <Trans>Done</Trans>
          </DialogClose>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function initials(name: string) {
  return name
    .split(/\s+/)
    .slice(0, 2)
    .map((part) => part[0]?.toUpperCase() ?? "")
    .join("");
}
