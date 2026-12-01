import { productName } from "@gremlet/domain";
import { Button } from "@gremlet/ui/components/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@gremlet/ui/components/card";
import { Trans } from "@lingui/react/macro";
import { type ReactNode, useState } from "react";
import { ThemeMenu } from "./theme-menu";
import { WebAuthError } from "./web-auth-api";

export function AuthPage({
  title,
  description,
  children,
  titleClassName = "font-display text-3xl font-normal",
}: {
  title: ReactNode;
  description?: ReactNode;
  children?: ReactNode;
  titleClassName?: string;
}) {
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
            <CardTitle className={titleClassName}>
              <h1>{title}</h1>
            </CardTitle>
            {description && <CardDescription>{description}</CardDescription>}
          </CardHeader>
          {children && <CardContent>{children}</CardContent>}
        </Card>
      </div>
    </main>
  );
}

export function AuthStatus({ offline, retry }: { offline: boolean; retry: () => void }) {
  if (offline) {
    return (
      <AuthPage title={<Trans>Could not reach the instance</Trans>}>
        <Button type="button" variant="outline" onClick={retry}>
          <Trans>Try again</Trans>
        </Button>
      </AuthPage>
    );
  }

  return (
    <AuthPage title={<Trans>Checking your session</Trans>}>
      <p role="status" className="text-sm text-muted-foreground">
        <Trans>Loading…</Trans>
      </p>
    </AuthPage>
  );
}

export function AuthForm({
  children,
  action,
  onSubmit,
  describeError = authError,
}: {
  children: ReactNode;
  action: ReactNode;
  onSubmit: (fields: FormData) => Promise<void>;
  describeError?: (status: number) => ReactNode;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<number | null>(null);

  return (
    <form
      className="space-y-4"
      onSubmit={async (event) => {
        event.preventDefault();
        if (busy) return;
        const form = event.currentTarget;
        setBusy(true);
        setError(null);
        try {
          await onSubmit(new FormData(form));
          form.reset();
        } catch (cause) {
          setError(cause instanceof WebAuthError ? cause.status : 0);
        } finally {
          setBusy(false);
        }
      }}
    >
      <fieldset disabled={busy} className="space-y-4">
        {children}
        <Button type="submit" className="w-full">
          {busy ? <Trans>Submitting…</Trans> : action}
        </Button>
      </fieldset>
      {error !== null && (
        <p role="alert" className="text-sm text-destructive">
          {describeError(error)}
        </p>
      )}
    </form>
  );
}

export function authError(status: number): ReactNode {
  switch (status) {
    case 400:
      return <Trans>Check the fields and try again.</Trans>;
    case 401:
      return <Trans>The email or password is incorrect.</Trans>;
    case 403:
      return (
        <Trans>
          The request was rejected. For first-run setup, check the current setup code in the server
          log.
        </Trans>
      );
    case 409:
      return <Trans>This instance has already been set up.</Trans>;
    case 429:
      return <Trans>Too many attempts. Wait before trying again.</Trans>;
    default:
      return <Trans>Could not reach the instance. Try again.</Trans>;
  }
}
