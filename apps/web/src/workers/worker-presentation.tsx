import { Badge } from "@gremlet/ui/components/badge";
import { Trans, useLingui } from "@lingui/react/macro";
import { Laptop, Server } from "lucide-react";
import { useContext } from "react";
import { ApiSessionContext } from "../api-session";
import type { Worker } from "../company/workspace/queries";

const connectionTone = {
  online: "bg-status-done",
  offline: "bg-status-idle",
  revoked: "bg-status-failed",
} satisfies Record<Worker["status"], string>;

export function WorkerStatus({ worker }: { worker: Worker }) {
  const { t } = useLingui();
  const status = {
    online: t`Online`,
    offline: t`Offline`,
    revoked: t`Revoked`,
  }[worker.status];

  return (
    <div className="flex flex-wrap items-center gap-1.5">
      <Badge variant="outline">
        <span aria-hidden className={`size-1.5 rounded-full ${connectionTone[worker.status]}`} />
        {status}
      </Badge>
      {worker.status === "online" && worker.availability !== "accepting" && (
        <Badge variant="secondary">
          {worker.availability === "draining" ? <Trans>Draining</Trans> : <Trans>Paused</Trans>}
        </Badge>
      )}
    </div>
  );
}

export function WorkerIcon({ worker }: { worker: Worker }) {
  const Icon = worker.owner_member_id ? Laptop : Server;
  return (
    <span className="grid size-9 shrink-0 place-items-center rounded-lg border bg-muted/40 text-muted-foreground">
      <Icon aria-hidden className="size-4" />
    </span>
  );
}

export function WorkerOwnership({ worker }: { worker: Worker }) {
  const memberId = useContext(ApiSessionContext)?.memberId;
  if (!worker.owner_member_id)
    return worker.container_runtime ? (
      <Trans>Shared worker · runs attempts in containers</Trans>
    ) : (
      <Trans>Shared worker · runs nothing without containers</Trans>
    );
  if (worker.owner_member_id === memberId) return <Trans>Your personal worker</Trans>;
  return <Trans>Personal worker</Trans>;
}
