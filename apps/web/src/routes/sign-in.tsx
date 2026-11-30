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
import { Trans } from "@lingui/react/macro";
import { createFileRoute, Link } from "@tanstack/react-router";
import { ArrowLeft } from "lucide-react";
import { useState } from "react";
import { ThemeMenu } from "../theme-menu";

export const Route = createFileRoute("/sign-in")({ component: SignIn });

function SignIn() {
  const [submitted, setSubmitted] = useState(false);

  return (
    <main id="main-content" tabIndex={-1} className="grid min-h-svh grid-rows-[auto_1fr]">
      <header className="flex items-center justify-between gap-3 border-b bg-card/55 px-5 py-3 sm:px-8">
        <Link
          to="/inbox"
          className="inline-flex items-center gap-2 text-sm font-medium text-primary hover:underline"
        >
          <ArrowLeft className="size-4" aria-hidden />
          <Trans>Workspace preview</Trans>
        </Link>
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
                <Trans>Sign in</Trans>
              </h1>
            </CardTitle>
            <CardDescription>
              <Trans>
                This form is a preview. It does not connect to a server or send your credentials.
              </Trans>
            </CardDescription>
          </CardHeader>
          <CardContent>
            <form
              className="space-y-4"
              onSubmit={(event) => {
                event.preventDefault();
                setSubmitted(true);
              }}
            >
              <div className="space-y-2">
                <Label htmlFor="sign-in-email">
                  <Trans>Email</Trans>
                </Label>
                <Input id="sign-in-email" type="email" autoComplete="username" required />
              </div>
              <div className="space-y-2">
                <Label htmlFor="sign-in-password">
                  <Trans>Password</Trans>
                </Label>
                <Input
                  id="sign-in-password"
                  type="password"
                  autoComplete="current-password"
                  required
                />
              </div>
              <Button type="submit" className="w-full">
                <Trans>Sign in</Trans>
              </Button>
              <output className="block text-sm text-muted-foreground empty:hidden">
                {submitted && <Trans>Sign-in is not connected yet. Nothing was sent.</Trans>}
              </output>
            </form>
          </CardContent>
        </Card>
      </div>
    </main>
  );
}
