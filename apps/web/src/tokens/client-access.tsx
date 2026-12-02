import { Trans } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { useId } from "react";

export function ClientAccess() {
  const headingId = useId();
  return (
    <section aria-labelledby={headingId} className="space-y-3 rounded-xl border bg-card p-4 sm:p-5">
      <h2 id={headingId} className="font-display text-2xl tracking-tight">
        <Trans>Use Gremlet from another client</Trans>
      </h2>
      <p className="max-w-prose text-sm text-muted-foreground">
        <Trans>
          For a client that cannot sign in through a browser, such as a script, the command line on
          a server or an MCP client, make a personal access token. It acts as you and can do no more
          than you.
        </Trans>
      </p>
      <Link
        to="/settings/tokens"
        className="inline-flex min-h-11 items-center text-sm text-link underline-offset-4 hover:underline sm:min-h-0"
      >
        <Trans>Tokens</Trans>
      </Link>
    </section>
  );
}
