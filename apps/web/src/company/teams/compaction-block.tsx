import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { Input } from "@gremlet/ui/components/input";
import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";
import { harnessNames } from "../../workers/login-queries";
import { type Team, useHarnesses, useUpdateTeam } from "../queries";

export const minimumThreshold = 30_000;
export const maximumThreshold = 10_000_000;

const thresholdOf = (team: Team) => {
  const compaction = (team.settings as { compaction?: { threshold_tokens?: number | null } } | null)
    ?.compaction;
  return compaction?.threshold_tokens ?? null;
};

/** The size of the context at which a team's harness compacts the conversation, or the harness's own. */
export function CompactionBlock({ team }: { team: Team }) {
  const { t } = useLingui();
  const update = useUpdateTeam(team.id);
  const harnesses = useHarnesses();
  const offers =
    harnesses.data?.items.find((entry) => entry.harness === team.harness)?.compaction_threshold ??
    null;
  const current = thresholdOf(team);
  const [typed, setTyped] = useState("");
  const [problem, setProblem] = useState("");
  const readOnly = Boolean(team.archived_at || team.dismissed_at);
  const count = new Intl.NumberFormat();

  async function save(threshold: number | null) {
    setProblem("");
    try {
      await update.mutateAsync({
        settings: {
          ...((team.settings as Record<string, unknown> | null) ?? {}),
          compaction: { threshold_tokens: threshold },
        },
      });
      setTyped("");
    } catch {
      setProblem(t`Couldn’t save the threshold. Try again.`);
    }
  }

  function submit() {
    const tokens = Number(typed);
    if (!Number.isInteger(tokens) || typed.trim() === "")
      return setProblem(t`Enter a whole number of tokens.`);
    if (tokens < minimumThreshold)
      return setProblem(
        t`The least it can be is ${count.format(minimumThreshold)} tokens: below that, a harness compacts before every request.`,
      );
    if (tokens > maximumThreshold)
      return setProblem(t`The most it can be is ${count.format(maximumThreshold)} tokens.`);
    void save(tokens);
  }

  return (
    <Card className="py-4" data-compaction data-compaction-offers={offers === false ? "no" : "yes"}>
      <CardContent className="grid gap-3">
        <h2 className="text-lg font-semibold">
          <Trans>Compact the context at</Trans>
        </h2>
        {offers === false ? (
          <p className="text-sm text-muted-foreground">
            <Trans>
              {harnessNames[team.harness]} keeps its own compaction size, so a team cannot set one.
            </Trans>
          </p>
        ) : (
          <>
            <p
              className="text-sm text-muted-foreground"
              data-compaction-source={current === null ? "default" : "set"}
            >
              {current === null ? (
                <Trans>The harness’s own. Nothing is set for this team.</Trans>
              ) : (
                <Trans>Set for this team: {count.format(current)} tokens.</Trans>
              )}{" "}
              <Trans>A change applies from the next run.</Trans>
            </p>
            {!readOnly && (
              <form
                className="flex flex-wrap items-end gap-2"
                onSubmit={(event) => {
                  event.preventDefault();
                  submit();
                }}
              >
                <div className="grid gap-1 text-sm">
                  <label htmlFor={`compaction-${team.id}`}>
                    <Trans>Tokens</Trans>
                  </label>
                  <Input
                    id={`compaction-${team.id}`}
                    inputMode="numeric"
                    value={typed}
                    placeholder={current === null ? t`The harness’s own` : String(current)}
                    onChange={(event) => {
                      setTyped(event.target.value);
                      setProblem("");
                    }}
                    aria-invalid={problem !== ""}
                  />
                </div>
                <Button type="submit" size="sm" disabled={typed.trim() === "" || update.isPending}>
                  <Trans>Set threshold</Trans>
                </Button>
                {current !== null && (
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={update.isPending}
                    onClick={() => void save(null)}
                  >
                    <Trans>Use the harness’s own</Trans>
                  </Button>
                )}
              </form>
            )}
            {problem && (
              <p role="alert" className="text-sm text-destructive">
                {problem}
              </p>
            )}
          </>
        )}
      </CardContent>
    </Card>
  );
}
