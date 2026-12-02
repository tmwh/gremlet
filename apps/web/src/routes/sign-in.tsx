import { Trans } from "@lingui/react/macro";
import { createFileRoute, Link, Navigate } from "@tanstack/react-router";
import { AuthPage, AuthStatus } from "../auth-page";
import { SignInForm } from "../sign-in-form";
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
      <SignInForm />
    </AuthPage>
  );
}
