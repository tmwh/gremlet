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
import { Trans, useLingui } from "@lingui/react/macro";
import { type FormEvent, useId, useState } from "react";
import { sentence } from "../../issue-view/terminal-access";
import { type Team, useTeams } from "../queries";
import { controlClass, Field } from "../teams/fields";
import { HireRequestCard } from "./hire-card";
import { type HireBudget, type HireRequest, useStaffingActions } from "./staffing-api";

type Props = { team: Team; open: boolean; onOpenChange: (open: boolean) => void };

const reason = (refusal: unknown) => (refusal instanceof Error ? sentence(refusal.message) : "");

// A person hires one team of a kind under a managing team, or brings back a dismissed one.
// A person's own hire is not sent for approval: the request comes back ready, refused, or
// waiting for a worker, and the dialog shows it.
export function HireOneDialog({
  managing,
  childKey,
  dismissed,
  open,
  onOpenChange,
}: {
  managing: Team;
  childKey: string;
  dismissed?: Team;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useLingui();
  const id = useId();
  const actions = useStaffingActions();
  const [hours, setHours] = useState("");
  const [dollars, setDollars] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [result, setResult] = useState<HireRequest>();

  async function hire(event: FormEvent) {
    event.preventDefault();
    setError("");
    const budgets: HireBudget[] = [];
    if (hours.trim()) {
      budgets.push({
        metric: "run_seconds",
        period: "week",
        limit: Math.round(Number(hours) * 3600),
      });
    }
    if (dollars.trim()) budgets.push({ metric: "cost", period: "month", limit: Number(dollars) });
    setPending(true);
    try {
      setResult(await actions.hire(managing.id, childKey, budgets));
    } catch (refusal) {
      setError(reason(refusal) || t`Could not hire the team. Try again.`);
    } finally {
      setPending(false);
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (pending) return;
        onOpenChange(next);
      }}
    >
      <DialogContent className="sm:max-w-xl" data-hire-one>
        <DialogHeader>
          <DialogTitle>
            {dismissed ? (
              <Trans>Bring back {dismissed.name}</Trans>
            ) : (
              <Trans>
                Hire a {childKey} team under {managing.name}
              </Trans>
            )}
          </DialogTitle>
          <DialogDescription>
            {dismissed ? (
              <Trans>
                Hiring this kind of team again brings {dismissed.name} back with its memory and its
                earlier issues. No new team is made. You hire it yourself, so nobody is asked to
                approve it.
              </Trans>
            ) : (
              <Trans>
                You hire it yourself, so nobody is asked to approve it. It is checked against the
                hiring policy, and a limit it passes is shown on the request.
              </Trans>
            )}
          </DialogDescription>
        </DialogHeader>
        {result && <HireRequestCard hire={result} />}
        {!result && (
          <form id={`${id}-form`} onSubmit={hire} className="grid gap-3 sm:grid-cols-2">
            <Field
              id={`${id}-hours`}
              label={t`Run time a week, in hours`}
              hint={t`Carved from ${managing.name}'s budget. Empty: no budget of its own.`}
            >
              <input
                id={`${id}-hours`}
                type="number"
                min={0}
                step="any"
                value={hours}
                disabled={pending}
                onChange={(event) => setHours(event.target.value)}
                className={controlClass}
              />
            </Field>
            <Field id={`${id}-dollars`} label={t`Cost a month, in US dollars`}>
              <input
                id={`${id}-dollars`}
                type="number"
                min={0}
                step="any"
                value={dollars}
                disabled={pending}
                onChange={(event) => setDollars(event.target.value)}
                className={controlClass}
              />
            </Field>
          </form>
        )}
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <DialogClose render={<Button variant="outline" disabled={pending} />}>
            {result ? <Trans>Close</Trans> : <Trans>Cancel</Trans>}
          </DialogClose>
          {!result && (
            <Button type="submit" form={`${id}-form`} disabled={pending}>
              {pending ? (
                <Trans>Hiring…</Trans>
              ) : dismissed ? (
                <Trans>Bring back {dismissed.name}</Trans>
              ) : (
                <Trans>Hire a {childKey} team</Trans>
              )}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

// Dismissing a team hired on demand: it and every team below it are archived with their
// agents, and their budgets go back to what they were carved from. The platform refuses while
// one of them has work (team_busy) or a standing team sits below (standing_below); its reason
// names what blocks it.
export function DismissTeamDialog({ team, open, onOpenChange }: Props) {
  const { t } = useLingui();
  const actions = useStaffingActions();
  const teams = useTeams().data ?? [];
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const below: Team[] = [];
  for (let level = [team.id]; level.length > 0; ) {
    const next = teams.filter(
      (entry) => entry.parent_team_id && level.includes(entry.parent_team_id),
    );
    below.push(...next);
    level = next.map((entry) => entry.id);
  }

  async function dismiss() {
    setError("");
    setPending(true);
    try {
      await actions.dismiss(team);
      onOpenChange(false);
    } catch (refusal) {
      setError(reason(refusal) || t`Could not dismiss ${team.name}. Try again.`);
    } finally {
      setPending(false);
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (pending) return;
        onOpenChange(next);
        if (!next) setError("");
      }}
    >
      <DialogContent role="alertdialog" className="sm:max-w-lg" showCloseButton={false}>
        <DialogHeader>
          <DialogTitle>
            <Trans>Dismiss {team.name}?</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              {team.name} is archived with its agents, and its budgets return to what they were
              carved from. Its issues, conversations and sessions are kept, and hiring this kind of
              team again brings it back with its memory.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        {below.length > 0 && (
          <p className="text-sm" data-dismisses>
            <Trans>
              Dismisses {below.length + 1} teams:{" "}
              {[team, ...below].map((entry) => entry.name).join(", ")}
            </Trans>
          </p>
        )}
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <DialogClose render={<Button variant="outline" disabled={pending} />}>
            <Trans>Cancel</Trans>
          </DialogClose>
          <Button variant="destructive" disabled={pending} onClick={() => void dismiss()}>
            {pending ? <Trans>Dismissing…</Trans> : <Trans>Dismiss {team.name}</Trans>}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

// Keeping a team hired on demand makes it a standing team: it is no longer dismissed when idle,
// and no managing team can dismiss it. There is no way back, so it is asked once.
export function KeepTeamDialog({ team, open, onOpenChange }: Props) {
  const { t } = useLingui();
  const actions = useStaffingActions();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");

  async function keep() {
    setError("");
    setPending(true);
    try {
      await actions.keep(team);
      onOpenChange(false);
    } catch (refusal) {
      setError(reason(refusal) || t`Could not keep ${team.name}. Try again.`);
    } finally {
      setPending(false);
    }
  }

  return (
    <Dialog open={open} onOpenChange={(next) => !pending && onOpenChange(next)}>
      <DialogContent className="sm:max-w-lg" showCloseButton={false}>
        <DialogHeader>
          <DialogTitle>
            <Trans>Keep {team.name}?</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              {team.name} becomes a standing team. It is no longer dismissed when idle, and no
              managing team can dismiss it. Only archiving ends it.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <DialogClose render={<Button variant="outline" disabled={pending} />}>
            <Trans>Cancel</Trans>
          </DialogClose>
          <Button disabled={pending} onClick={() => void keep()}>
            <Trans>Keep {team.name}</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
