import { productName } from "@gremlet/domain";
import { Button } from "@gremlet/ui/components/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@gremlet/ui/components/card";
import { Input } from "@gremlet/ui/components/input";
import { Label } from "@gremlet/ui/components/label";
import { Trans, useLingui } from "@lingui/react/macro";
import { type FormEvent, useEffect, useId, useState } from "react";
import { ThemeMenu } from "../theme-menu";

/** Where the page is in reading the link and setting the password. */
type State =
  | { kind: "checking" }
  | { kind: "form" }
  | { kind: "short" }
  | { kind: "gone" }
  | { kind: "many" }
  | { kind: "failed" }
  | { kind: "done" };

/** The token travels in the fragment, so it never reaches a server or a proxy log. */
function tokenFromHash() {
  const token = window.location.hash.replace(/^#/, "").trim();
  return token.startsWith("gremlet_reset_") ? token : "";
}

async function post(path: string, body: unknown): Promise<Response> {
  return fetch(`${window.location.origin}${path}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
    cache: "no-store",
  });
}

export function PasswordResetPage() {
  const { t } = useLingui();
  const fieldId = useId();
  const [state, setState] = useState<State>({ kind: "checking" });
  const [token] = useState(tokenFromHash);
  const [password, setPassword] = useState("");

  useEffect(() => {
    if (!token) {
      setState({ kind: "gone" });
      return;
    }
    let live = true;
    void (async () => {
      try {
        const response = await post("/v1/password-reset/lookup", { token });
        if (!live) return;
        if (response.status === 429) setState({ kind: "many" });
        else if (response.ok) setState({ kind: "form" });
        else if (response.status === 404) setState({ kind: "gone" });
        else setState({ kind: "failed" });
      } catch {
        if (live) setState({ kind: "failed" });
      }
    })();
    return () => {
      live = false;
    };
  }, [token]);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    try {
      const response = await post("/v1/password-reset", { token, password });
      if (response.ok) setState({ kind: "done" });
      else if (response.status === 429) setState({ kind: "many" });
      else if (response.status === 404) setState({ kind: "gone" });
      else if (response.status === 400 || response.status === 422) setState({ kind: "short" });
      else setState({ kind: "failed" });
    } catch {
      setState({ kind: "failed" });
    }
  }

  return (
    <main id="main-content" tabIndex={-1} className="grid min-h-svh grid-rows-[auto_1fr]">
      <header className="flex justify-end border-b bg-card/55 px-5 py-3 sm:px-8">
        <ThemeMenu />
      </header>
      <div className="mx-auto grid w-full max-w-md content-center px-5 py-12">
        <div className="mb-6 flex items-center justify-center gap-3 font-semibold">
          <img src="/favicon.svg" alt="" width="36" height="36" className="rounded-lg" />
          {productName}
        </div>
        <Card className="border ring-0">
          <CardHeader>
            <CardTitle className="font-display text-3xl font-normal">
              <h1>
                {state.kind === "done" ? (
                  <Trans>Your password is changed</Trans>
                ) : state.kind === "gone" ? (
                  <Trans>This link does not work</Trans>
                ) : (
                  <Trans>Set a new password</Trans>
                )}
              </h1>
            </CardTitle>
            <CardDescription>
              {state.kind === "done" ? (
                <Trans>Sign in with the new one. The link is used up.</Trans>
              ) : state.kind === "gone" ? (
                <Trans>
                  It was used already, ran out after its hour, or is not a link {productName} made.
                  Ask an owner or admin of your organization for a new one.
                </Trans>
              ) : (
                <Trans>The link works once. Afterwards you sign in with the new password.</Trans>
              )}
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-4">
            {state.kind === "checking" && (
              <p role="status" className="text-sm text-muted-foreground">
                <Trans>Reading the link…</Trans>
              </p>
            )}
            {(state.kind === "form" || state.kind === "short") && (
              <form onSubmit={submit} className="space-y-3">
                <div className="space-y-1">
                  <Label htmlFor={fieldId}>
                    <Trans>New password</Trans>
                  </Label>
                  <Input
                    id={fieldId}
                    type="password"
                    autoComplete="new-password"
                    value={password}
                    onChange={(event) => setPassword(event.target.value)}
                  />
                  <p className="text-xs text-muted-foreground">
                    {state.kind === "short" ? (
                      <span role="alert" className="text-destructive">
                        <Trans>Use at least 10 characters.</Trans>
                      </span>
                    ) : (
                      <Trans>At least 10 characters.</Trans>
                    )}
                  </p>
                </div>
                <Button type="submit" disabled={!password}>
                  <Trans>Set password</Trans>
                </Button>
              </form>
            )}
            {state.kind === "many" && (
              <p role="alert" className="text-sm text-destructive">
                <Trans>Too many attempts. Wait before trying again.</Trans>
              </p>
            )}
            {state.kind === "failed" && (
              <p role="alert" className="text-sm text-destructive">
                <Trans>Could not set the password. Try again.</Trans>
              </p>
            )}
            {(state.kind === "gone" || state.kind === "done" || state.kind === "many") && (
              <a
                href="/sign-in"
                className="inline-flex h-9 w-fit items-center justify-center rounded-lg border border-input bg-background px-3 text-sm font-medium hover:bg-accent"
              >
                <Trans>Sign in</Trans>
              </a>
            )}
          </CardContent>
        </Card>
      </div>
    </main>
  );
}
