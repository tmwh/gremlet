import type { components } from "@gremlet/api-client";
import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { useCompany } from "../queries";

// RUN-17: a run the platform has given up waiting for. Its worker never came back, so nothing
// moves until a person ends it, and what the worker still holds comes back as a leftover.
type Schemas = components["schemas"];
type RecoveryWaiting = Schemas["RecoveryWaiting"];

// The runs that need recovery, with what the platform said about each, in one read.
export function useRecoveryList(enabled = true) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("recoveries"),
    enabled: Boolean(company.scope) && enabled,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, response } = await client.GET("/v1/recoveries", {
        params: { header },
        signal,
      });
      if (!response.ok || !data) throw new Error("Could not read the runs that need recovery.");
      return data.items;
    },
  });
}

function RecoveryRow({ waiting, onEnded }: { waiting: RecoveryWaiting; onEnded?: () => void }) {
  const { t } = useLingui();
  const company = useCompany();
  const [refused, setRefused] = useState<string>();
  const end = useMutation({
    mutationFn: async (runId: string) => {
      const { client, header } = company.request();
      const { error, response } = await client.POST("/v1/runs/{run_id}/force_end", {
        params: { header, path: { run_id: runId } },
        body: {},
      });
      if (!response.ok) throw new Error(error?.detail ?? t`The run could not be ended.`);
    },
    onSuccess: onEnded,
    onError: (error: Error) => setRefused(error.message),
  });
  return (
    <li data-recovery={waiting.key} className="grid gap-1.5 py-1.5">
      <span className="flex flex-wrap items-baseline gap-2">
        <Link
          to="/issues"
          search={{ issue: waiting.key }}
          className="font-mono underline underline-offset-2"
        >
          {waiting.key}
        </Link>
        <span className="text-muted-foreground">{waiting.title}</span>
      </span>
      {waiting.said && (
        <span className="text-sm text-muted-foreground" data-recovery-said>
          {waiting.said}
        </span>
      )}
      <span className="flex flex-wrap items-center gap-2">
        <Button
          size="sm"
          variant="outline"
          disabled={end.isPending}
          data-recovery-end={waiting.key}
          onClick={() => end.mutate(waiting.run_id)}
        >
          <Trans>End the run now</Trans>
        </Button>
        <span className="text-xs text-muted-foreground">
          <Trans>
            The team is free to take its next issue, and what the worker still holds comes back as a
            leftover.
          </Trans>
        </span>
      </span>
      {refused && (
        <p role="alert" className="text-sm text-destructive">
          {refused}
        </p>
      )}
    </li>
  );
}

// A run that needs recovery, as its own card wherever a person already looks.
export function RecoveryCard({ onEnded }: { onEnded?: () => void }) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const company = useCompany();
  const waiting = useRecoveryList();
  const items = waiting.data ?? [];
  if (items.length === 0) return null;
  return (
    <Card className="mb-4 py-3" data-recovery-card>
      <CardContent className="grid gap-1.5">
        <p className="font-medium">
          <Trans>A run needs recovery</Trans>
        </p>
        <p className="text-sm text-muted-foreground">
          <Trans>
            Its worker never came back, so nothing moves on the issue until someone ends the run.
          </Trans>
        </p>
        <ul aria-label={t`Runs that need recovery`} className="divide-y">
          {items.map((item) => (
            <RecoveryRow
              key={item.run_id}
              waiting={item}
              onEnded={() => {
                void queryClient.invalidateQueries({ queryKey: company.key("recoveries") });
                onEnded?.();
              }}
            />
          ))}
        </ul>
      </CardContent>
    </Card>
  );
}

// The same card on the inbox, which has no issue list of its own to refresh.
export function InboxRecoveryCard() {
  return <RecoveryCard />;
}
