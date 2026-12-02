import type { components } from "@gremlet/api-client";
import { Input } from "@gremlet/ui/components/input";
import { Label } from "@gremlet/ui/components/label";
import { Trans } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { AuthForm, AuthPage, AuthStatus, authError } from "../auth-page";
import { useWebAuth } from "../web-auth";

export const Route = createFileRoute("/invite/$token")({ component: Invite });

function roleName(role: components["schemas"]["Role"]): ReactNode {
  switch (role) {
    case "owner":
      return <Trans>an owner</Trans>;
    case "admin":
      return <Trans>an admin</Trans>;
    case "member":
      return <Trans>a member</Trans>;
  }
}

function inviteError(status: number): ReactNode {
  switch (status) {
    case 401:
      return (
        <Trans>
          This email already has an account here. Enter that account's password to join with it.
        </Trans>
      );
    case 404:
      return (
        <Trans>
          This link does not work with this email address, or no longer works. Check the address, or
          ask for a new link.
        </Trans>
      );
    case 409:
      return <Trans>You are already a member of this organization. Sign in instead.</Trans>;
    default:
      return authError(status);
  }
}

function Invite() {
  const { token } = Route.useParams();
  const auth = useWebAuth();
  const navigate = useNavigate();
  const preview = useQuery({
    queryKey: ["invitation", token],
    queryFn: ({ signal }) => auth?.previewInvitation(token, signal) ?? null,
    enabled: auth !== null,
    retry: false,
    staleTime: Infinity,
  });

  if (!auth) {
    return (
      <AuthPage
        title={<Trans>Accept an invitation</Trans>}
        description={<Trans>Open the invitation link in a browser to accept it.</Trans>}
      />
    );
  }
  if (preview.isPending || preview.isError) {
    return <AuthStatus offline={preview.isError} retry={() => void preview.refetch()} />;
  }
  const invitation = preview.data;
  if (!invitation) {
    return (
      <AuthPage
        title={<Trans>This invitation link no longer works</Trans>}
        description={
          <Trans>
            A link works once and lasts seven days. Ask whoever invited you for a new one.
          </Trans>
        }
      >
        <Link to="/sign-in" className="text-sm text-primary underline">
          <Trans>Sign in</Trans>
        </Link>
      </AuthPage>
    );
  }

  const organization = invitation.organization_name;
  const inviter = invitation.invited_by;
  const role = roleName(invitation.role);
  return (
    <AuthPage
      title={<Trans>Join {organization}</Trans>}
      description={
        <Trans>
          {inviter} invited you to join as {role}.
        </Trans>
      }
    >
      <AuthForm
        action={<Trans>Join</Trans>}
        describeError={inviteError}
        onSubmit={async (fields) => {
          const name = String(fields.get("name") ?? "").trim();
          await auth.acceptInvitation({
            token,
            email: String(fields.get("email") ?? "").trim(),
            name: name || null,
            password: String(fields.get("password") ?? ""),
          });
          // The person lands where a sign-in lands, on the organization's issues, not on a
          // first setup: setup is finished, and the invitation is the only thing they came for.
          await navigate({ to: "/issues", replace: true });
        }}
      >
        <div className="space-y-2">
          <Label htmlFor="invite-email">
            <Trans>Email</Trans>
          </Label>
          <Input id="invite-email" name="email" type="email" autoComplete="username" required />
        </div>
        <div className="space-y-2">
          <Label htmlFor="invite-name">
            <Trans>Name</Trans>
          </Label>
          <Input id="invite-name" name="name" autoComplete="name" maxLength={200} />
          <p className="text-xs text-muted-foreground">
            <Trans>For a new account. An existing account keeps its name.</Trans>
          </p>
        </div>
        <div className="space-y-2">
          <Label htmlFor="invite-password">
            <Trans>Password</Trans>
          </Label>
          <Input
            id="invite-password"
            name="password"
            type="password"
            autoComplete="new-password"
            minLength={10}
            maxLength={1024}
            required
          />
          <p className="text-xs text-muted-foreground">
            <Trans>
              At least 10 characters. If this email already has an account here, its password.
            </Trans>
          </p>
        </div>
      </AuthForm>
    </AuthPage>
  );
}
