import type { components } from "@gremlet/api-client";
import { Button } from "@gremlet/ui/components/button";
import { Input } from "@gremlet/ui/components/input";
import { Label } from "@gremlet/ui/components/label";
import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useContext, useId, useState } from "react";
import { ApiSessionContext } from "../api-session";
import { result, useCompany } from "../company/queries";

type Role = components["schemas"]["Role"];

const selectClass =
  "h-8 rounded-lg border border-input bg-transparent px-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";

export function MemberSettings() {
  const { t } = useLingui();
  const company = useCompany();
  const session = useContext(ApiSessionContext);
  const queryClient = useQueryClient();
  const headingId = useId();
  const roleId = useId();
  const emailId = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [link, setLink] = useState<string>();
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

  async function changeRole(memberId: string, role: Role) {
    const { client, header } = company.request();
    await run(
      () =>
        client.POST("/v1/members/{member_id}", {
          params: { header, path: { member_id: memberId } },
          body: { role },
        }),
      t`Could not change the role.`,
    );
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

  return (
    <section aria-labelledby={headingId} className="space-y-5 rounded-xl border bg-card p-4 sm:p-5">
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
      <ul className="divide-y rounded-lg border">
        {members.data?.map((member) => {
          const editable =
            manages &&
            member.id !== session.memberId &&
            (member.role !== "owner" || company.role === "owner");
          return (
            <li key={member.id} className="flex items-center justify-between gap-3 px-3 py-2">
              <span className="text-sm">{member.name}</span>
              {editable ? (
                <select
                  aria-label={t`Role of ${member.name}`}
                  className={selectClass}
                  value={member.role}
                  disabled={busy}
                  onChange={(event) => void changeRole(member.id, event.target.value as Role)}
                >
                  {roles.map(([value, label]) => (
                    <option key={value} value={value}>
                      {label}
                    </option>
                  ))}
                </select>
              ) : (
                <span className="text-sm text-muted-foreground">{roleLabel(member.role)}</span>
              )}
            </li>
          );
        })}
      </ul>

      {manages && (
        <form onSubmit={invite} className="space-y-3">
          <h3 className="font-medium">
            <Trans>Invite by link</Trans>
          </h3>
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
          <p className="text-xs text-muted-foreground">
            <Trans>
              The link works once and lasts 7 days. Nothing is sent: give the person the link
              privately, as you would a password. With an email, they must also type that address to
              join.
            </Trans>
          </p>
          {link && (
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
              <li key={invitation.id} className="flex items-center justify-between gap-3 px-3 py-2">
                <span className="text-sm">
                  {roleLabel(invitation.role)}
                  {invitation.email ? ` · ${invitation.email}` : ""}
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

      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
    </section>
  );
}
