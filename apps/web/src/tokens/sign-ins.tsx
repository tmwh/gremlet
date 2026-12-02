import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { useId, useState } from "react";
import { useWebAuth } from "../web-auth";
import { type SignIn, useRevokeSignIn, useSignIns } from "./tokens-api";

const audienceLabels = {
  mcp: msg`MCP clients`,
  api: msg`CLI, REST and the change stream`,
};

const phoneButton = "max-[760px]:min-h-11";
const dialogClass = "max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-md";

/** Connected apps and CLI sign-ins: what a member allowed through the browser, each with its host. */
export function SignIns() {
  const { t, i18n } = useLingui();
  const headingId = useId();
  const signIns = useSignIns();
  const [revoking, setRevoking] = useState<SignIn>();
  const rows = signIns.data?.pages.flatMap((page) => page.items) ?? [];
  const auth = useWebAuth();
  const organization =
    auth?.state.kind === "signed-in" ? auth.state.info.organizations[0] : undefined;
  const day = (iso: string) => i18n.date(new Date(iso), { day: "numeric", month: "short" });
  const at = (iso: string) => i18n.date(new Date(iso), { dateStyle: "medium", timeStyle: "short" });

  return (
    <section
      aria-labelledby={headingId}
      className="space-y-4 rounded-xl border bg-card p-4 sm:p-5"
      data-sign-ins
    >
      <header className="max-w-prose space-y-1">
        <h2 id={headingId} className="font-display text-2xl tracking-tight">
          <Trans>Connected apps and CLI sign-ins</Trans>
        </h2>
        <p className="text-sm text-muted-foreground">
          <Trans>
            What you allowed to act as you in {organization?.name ?? "this organization"}. Revoke
            one and it is refused at its next request.
          </Trans>
        </p>
      </header>
      {signIns.isError ? (
        <div className="flex flex-wrap items-center gap-3">
          <p role="alert" className="text-sm">
            <Trans>Could not load this list.</Trans>
          </p>
          <Button
            variant="outline"
            size="sm"
            className={phoneButton}
            onClick={() => void signIns.refetch()}
          >
            <Trans>Try again</Trans>
          </Button>
        </div>
      ) : signIns.isPending ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading…</Trans>
        </p>
      ) : rows.length === 0 ? (
        <p className="border-t pt-3 text-sm text-muted-foreground" data-sign-ins-empty>
          <Trans>
            Nothing is connected. An MCP client or the CLI appears here after you approve it.
          </Trans>
        </p>
      ) : (
        <ul className="divide-y border-t">
          {rows.map((row) => (
            <li
              key={row.id}
              data-sign-in={row.id}
              className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 py-3"
            >
              <div className="min-w-0 flex-1 basis-56 space-y-1">
                <p className="text-sm font-medium wrap-anywhere">
                  {row.client.kind === "builtin" ? row.client.name : `“${row.client.name}”`}{" "}
                  <span className="font-mono text-xs font-normal text-muted-foreground">
                    {row.client.kind === "builtin" ? (
                      <Trans>part of Gremlet</Trans>
                    ) : (
                      row.client.host
                    )}
                  </span>
                  {row.client.kind === "registered" && (
                    <span
                      className="ml-2 rounded border border-destructive/40 bg-destructive/10 px-1.5 py-0.5 text-xs font-medium"
                      data-not-verified
                    >
                      <Trans>Not verified</Trans>
                    </span>
                  )}
                </p>
                <p className="text-xs text-muted-foreground wrap-anywhere" data-audiences>
                  {row.audiences.map((audience) => i18n._(audienceLabels[audience])).join(" · ")} ·{" "}
                  {row.scopes.join(", ")}
                </p>
                <p className="text-xs text-muted-foreground">
                  {t`Signed in ${at(row.signed_in_at)}`}
                  {" · "}
                  {row.last_used_at ? t`last used ${at(row.last_used_at)}` : t`never used`}
                  {" · "}
                  {t`ends ${day(row.expires_at)}`}
                </p>
              </div>
              <Button
                variant="outline"
                size="sm"
                className={phoneButton}
                aria-label={t`Revoke ${row.client.name}`}
                onClick={() => setRevoking(row)}
              >
                <Trans>Revoke</Trans>
              </Button>
            </li>
          ))}
        </ul>
      )}
      {signIns.hasNextPage && (
        <Button
          variant="outline"
          size="sm"
          className={phoneButton}
          disabled={signIns.isFetchingNextPage}
          onClick={() => void signIns.fetchNextPage()}
        >
          <Trans>Show more</Trans>
        </Button>
      )}
      {revoking && <DisconnectDialog signIn={revoking} onClose={() => setRevoking(undefined)} />}
    </section>
  );
}

function DisconnectDialog({ signIn, onClose }: { signIn: SignIn; onClose: () => void }) {
  const revoke = useRevokeSignIn();
  const [failed, setFailed] = useState(false);
  const name = signIn.client.name;
  return (
    <Dialog open onOpenChange={(open) => !open && !revoke.isPending && onClose()}>
      <DialogContent className={dialogClass} data-sign-in-confirm>
        <DialogHeader>
          <DialogTitle>
            <Trans>Disconnect “{name}”?</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              “{name}” is refused at its next request and has to ask you again. This cannot be
              undone.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        {failed && (
          <p role="alert" className="text-sm text-destructive">
            <Trans>Could not disconnect it. Try again.</Trans>
          </p>
        )}
        <DialogFooter>
          <DialogClose
            render={
              <Button variant="outline" className={phoneButton} disabled={revoke.isPending} />
            }
          >
            <Trans>Cancel</Trans>
          </DialogClose>
          <Button
            variant="destructive"
            className={phoneButton}
            disabled={revoke.isPending}
            onClick={() => {
              setFailed(false);
              revoke.mutate(signIn.id, { onSuccess: onClose, onError: () => setFailed(true) });
            }}
          >
            <Trans>Disconnect</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
