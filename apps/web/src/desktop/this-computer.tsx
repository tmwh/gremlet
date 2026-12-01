import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@gremlet/ui/components/card";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { hostBridge } from "../host-bridge";
import { getInstanceUrl } from "../instance-config";
import { desktop, type PairingInfo, type WorkerPhase } from "./api";
import { InstanceForm } from "./instance-form";
import { confirmPairing, signOutNative } from "./session";
import { desktopSessionKey, useDesktopSession } from "./session-provider";

export const phaseLabels = {
  not_paired: msg`Not paired`,
  pairing: msg`Waiting for confirmation`,
  connecting: msg`Connecting`,
  online: msg`Online`,
  offline: msg`Offline`,
  running_elsewhere: msg`Running elsewhere`,
} satisfies Record<WorkerPhase, unknown>;

const statusKey = ["desktop", "worker-status"];

function Detail({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <dt className="text-xs text-muted-foreground">{label}</dt>
      <dd className="font-mono text-sm break-all">{value}</dd>
    </div>
  );
}

function PairingPanel({
  pairing,
  signedIn,
  onConfirm,
  confirming,
  error,
  onCancel,
}: {
  pairing: PairingInfo;
  signedIn: boolean;
  onConfirm: () => void;
  confirming: boolean;
  error: string | null;
  onCancel: () => void;
}) {
  const { t } = useLingui();
  return (
    <Card className="border ring-0">
      <CardHeader>
        <CardTitle>
          <h2>
            <Trans>Pair this computer</Trans>
          </h2>
        </CardTitle>
        <CardDescription>
          <Trans>
            Check these details, then confirm. This computer becomes your personal worker.
          </Trans>
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        <dl className="grid gap-3 sm:grid-cols-2">
          <Detail label={t`Computer`} value={pairing.hostname} />
          <Detail label={t`Key fingerprint`} value={pairing.key_fingerprint} />
          <Detail label={t`Pairing id`} value={pairing.pairing_id} />
        </dl>
        <p className="rounded-md border bg-muted/40 p-3 text-sm">
          <Trans>
            Agents that run on your own computer run as your operating-system user and are not
            confined to their workspaces. They can read and change anything you can.
          </Trans>
        </p>
        {error ? (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        ) : null}
        <div className="flex gap-2">
          <Button disabled={!signedIn || confirming} onClick={onConfirm}>
            <Trans>Confirm pairing</Trans>
          </Button>
          <Button variant="outline" onClick={onCancel}>
            <Trans>Cancel pairing</Trans>
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}

export function ThisComputer() {
  const { i18n, t } = useLingui();
  const queryClient = useQueryClient();
  const status = useQuery({
    queryKey: statusKey,
    queryFn: desktop.workerStatus,
    refetchInterval: 2000,
    enabled: hostBridge.isDesktop(),
  });
  const refresh = () => queryClient.invalidateQueries({ queryKey: statusKey });
  const pair = useMutation({ mutationFn: desktop.startPairing, onSettled: refresh });
  const cancel = useMutation({ mutationFn: desktop.cancelPairing, onSettled: refresh });
  const view = status.data;
  const session = useDesktopSession();
  const organization = session.data?.organizations[0];
  const confirm = useMutation({
    mutationFn: async (pairing: PairingInfo) => {
      const origin = getInstanceUrl()?.origin;
      if (!origin || !organization) throw new Error("Sign in first.");
      return confirmPairing(origin, organization.id, pairing.code);
    },
    onSettled: refresh,
  });

  if (!hostBridge.isDesktop()) {
    return (
      <p className="text-sm text-muted-foreground">
        <Trans>This screen is only available in the Gremlet desktop app.</Trans>
      </p>
    );
  }

  return (
    <div className="space-y-6">
      <Card className="border ring-0">
        <CardHeader>
          <CardTitle>
            <h2>
              <Trans>Worker</Trans>
            </h2>
          </CardTitle>
          <CardDescription>
            <Trans>
              The worker on this computer keeps running in the menu bar when you close the window.
            </Trans>
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-4">
          {view ? (
            <>
              <Badge data-phase={view.phase}>{i18n._(phaseLabels[view.phase])}</Badge>
              {view.detail ? <p className="text-sm">{view.detail}</p> : null}
              <dl className="grid gap-3 sm:grid-cols-2">
                {view.server_url ? <Detail label={t`Instance`} value={view.server_url} /> : null}
                {view.worker_id ? <Detail label={t`Worker id`} value={view.worker_id} /> : null}
                {view.key_fingerprint ? (
                  <Detail label={t`Key fingerprint`} value={view.key_fingerprint} />
                ) : null}
              </dl>
              {view.phase === "not_paired" ? (
                <Button disabled={pair.isPending} onClick={() => pair.mutate()}>
                  <Trans>Pair this computer</Trans>
                </Button>
              ) : null}
              {pair.error ? (
                <p role="alert" className="text-sm text-destructive">
                  {String(pair.error)}
                </p>
              ) : null}
            </>
          ) : (
            <p className="text-sm text-muted-foreground">
              <Trans>Loading…</Trans>
            </p>
          )}
        </CardContent>
      </Card>
      {view?.pairing ? (
        <PairingPanel
          pairing={view.pairing}
          signedIn={organization !== undefined}
          confirming={confirm.isPending}
          error={confirm.error ? confirm.error.message : null}
          onConfirm={() => confirm.mutate(view.pairing as PairingInfo)}
          onCancel={() => cancel.mutate()}
        />
      ) : null}
      {session.data ? (
        <Card className="border ring-0">
          <CardHeader>
            <CardTitle>
              <h2>
                <Trans>Account</Trans>
              </h2>
            </CardTitle>
            <CardDescription>
              <Trans>Signed in as {session.data.user.email}.</Trans>
            </CardDescription>
          </CardHeader>
          <CardContent>
            <Button
              variant="outline"
              onClick={async () => {
                const origin = getInstanceUrl()?.origin;
                if (origin) {
                  await signOutNative(origin);
                  queryClient.removeQueries({ queryKey: ["company", origin] });
                }
                await queryClient.invalidateQueries({ queryKey: desktopSessionKey(origin) });
                window.location.hash = "#/desktop/sign-in";
              }}
            >
              <Trans>Sign out</Trans>
            </Button>
          </CardContent>
        </Card>
      ) : null}
      <InstanceSettings current={getInstanceUrl()?.origin} />
    </div>
  );
}

export function InstanceSettings({ current }: { current?: string }) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  return (
    <Card className="border ring-0">
      <CardHeader>
        <CardTitle>
          <h2>
            <Trans>Instance</Trans>
          </h2>
        </CardTitle>
        <CardDescription>
          {current ? (
            <Trans>This app is connected to {current}.</Trans>
          ) : (
            <Trans>This app is not connected to an instance.</Trans>
          )}
        </CardDescription>
      </CardHeader>
      <CardContent>
        <InstanceForm
          submitLabel={t`Save address`}
          onSaved={() => void queryClient.invalidateQueries({ queryKey: statusKey })}
        />
      </CardContent>
    </Card>
  );
}
