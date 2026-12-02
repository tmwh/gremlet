import { Input } from "@gremlet/ui/components/input";
import { Label } from "@gremlet/ui/components/label";
import { Trans } from "@lingui/react/macro";
import { AuthForm } from "./auth-page";
import { useWebAuth } from "./web-auth";

/** The email and password form of the sign-in page, for a page that signs in first and goes on. */
export function SignInForm() {
  const auth = useWebAuth();
  return (
    <AuthForm
      action={<Trans>Sign in</Trans>}
      onSubmit={(fields) =>
        auth
          ? auth.signIn({
              email: String(fields.get("email") ?? "").trim(),
              password: String(fields.get("password") ?? ""),
            })
          : Promise.resolve()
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
  );
}
