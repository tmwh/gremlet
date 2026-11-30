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
import { useQueryClient } from "@tanstack/react-query";
import { createFileRoute, redirect, useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { signInNative } from "../desktop/session";
import { desktopSessionKey } from "../desktop/session-provider";
import { hostBridge } from "../host-bridge";
import { getInstanceUrl } from "../instance-config";

export const Route = createFileRoute("/desktop/sign-in")({
  beforeLoad: () => {
    if (!hostBridge.isDesktop()) throw redirect({ to: "/sign-in" });
  },
  component: DesktopSignIn,
});

function DesktopSignIn() {
  const { t } = useLingui();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const origin = getInstanceUrl()?.origin ?? "";
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  return (
    <main id="main-content" tabIndex={-1} className="grid min-h-svh content-center px-5 py-12">
      <div className="mx-auto w-full max-w-md">
        <div className="mb-6 flex items-center justify-center gap-3 font-semibold">
          <img src="/favicon.svg" alt="" width="36" height="36" className="rounded-lg" />
          {productName}
        </div>
        <Card className="border ring-0">
          <CardHeader>
            <CardTitle className="font-display text-3xl font-normal">
              <h1>
                <Trans>Sign in</Trans>
              </h1>
            </CardTitle>
            <CardDescription>
              <Trans>Sign in to {origin}.</Trans>
            </CardDescription>
          </CardHeader>
          <CardContent>
            <form
              className="space-y-4"
              onSubmit={async (event) => {
                event.preventDefault();
                setBusy(true);
                setError(null);
                try {
                  await signInNative(origin, email, password);
                  setPassword("");
                  await queryClient.invalidateQueries({ queryKey: desktopSessionKey(origin) });
                  void navigate({ to: "/issues" });
                } catch (reason) {
                  setError(reason instanceof Error ? reason.message : String(reason));
                } finally {
                  setBusy(false);
                }
              }}
            >
              <div className="space-y-2">
                <Label htmlFor="desktop-email">{t`Email`}</Label>
                <Input
                  id="desktop-email"
                  type="email"
                  required
                  autoFocus
                  autoComplete="username"
                  value={email}
                  onChange={(event) => setEmail(event.target.value)}
                />
              </div>
              <div className="space-y-2">
                <Label htmlFor="desktop-password">{t`Password`}</Label>
                <Input
                  id="desktop-password"
                  type="password"
                  required
                  autoComplete="current-password"
                  value={password}
                  onChange={(event) => setPassword(event.target.value)}
                />
              </div>
              {error ? (
                <p role="alert" className="text-sm text-destructive">
                  {error}
                </p>
              ) : null}
              <Button type="submit" disabled={busy}>
                <Trans>Sign in</Trans>
              </Button>
            </form>
          </CardContent>
        </Card>
      </div>
    </main>
  );
}
