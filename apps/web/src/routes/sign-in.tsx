import { Input } from "@gremlet/ui/components/input";
import { Label } from "@gremlet/ui/components/label";
import { Trans } from "@lingui/react/macro";
import { createFileRoute, Link, Navigate } from "@tanstack/react-router";
import { AuthForm, AuthPage, AuthStatus } from "../auth-page";
import { useWebAuth } from "../web-auth";

export const Route = createFileRoute("/sign-in")({ component: SignIn });

function SignIn() {
  const auth = useWebAuth();
  if (!auth) {
    return (
      <AuthPage
        title={<Trans>Sign in</Trans>}
        description={<Trans>Browser sign-in is not available inside the desktop app.</Trans>}
      >
        <Link to="/inbox" className="text-sm text-primary underline">
          <Trans>Go to inbox</Trans>
        </Link>
      </AuthPage>
    );
  }
  if (auth.state.kind === "setup") return <Navigate to="/setup" replace />;
  if (auth.state.kind === "signed-in") return <Navigate to="/issues" replace />;
  if (auth.state.kind !== "signed-out") {
    return <AuthStatus offline={auth.state.kind === "error"} retry={auth.retry} />;
  }

  return (
    <AuthPage title={<Trans>Sign in</Trans>}>
      <AuthForm
        action={<Trans>Sign in</Trans>}
        onSubmit={(fields) =>
          auth.signIn({
            email: String(fields.get("email") ?? "").trim(),
            password: String(fields.get("password") ?? ""),
          })
        }
      >
        <div className="space-y-2">
          <Label htmlFor="sign-in-email">
            <Trans>Email</Trans>
          </Label>
          <Input id="sign-in-email" name="email" type="email" autoComplete="username" required />
        </div>
        <div className="space-y-2">
          <Label htmlFor="sign-in-password">
            <Trans>Password</Trans>
          </Label>
          <Input
            id="sign-in-password"
            name="password"
            type="password"
            autoComplete="current-password"
            maxLength={1024}
            required
          />
        </div>
      </AuthForm>
    </AuthPage>
  );
}
