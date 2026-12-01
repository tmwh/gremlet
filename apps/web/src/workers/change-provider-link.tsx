import { Trans } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { useTeam } from "../company/queries";
import { useAllWorkerLogins } from "./login-queries";

const linkClass = "text-sm text-link underline-offset-4 hover:underline";

// The way out of login_provider_mismatch: the worker whose chosen oh-my-pi login is of another
// provider than the team's models, where a person chooses another provider's login. The team's
// pinned worker when it has one, the one worker with a chosen oh-my-pi login otherwise, and the
// workers list when several could take the run. On the worker it opens at the provider the
// team's lead names, provider/model, so that line is marked.
export function ChangeProviderLink({ teamId }: { teamId?: string | null }) {
  const team = useTeam(teamId ?? "").data;
  const query = useAllWorkerLogins();
  const logins = query.data ?? [];
  const workers = [
    ...new Set(
      logins
        .filter((login) => login.harness === "oh_my_pi" && login.chosen)
        .map((login) => login.worker_id),
    ),
  ];
  const workerId =
    team?.target_worker_id && workers.includes(team.target_worker_id)
      ? team.target_worker_id
      : workers.length === 1
        ? workers[0]
        : undefined;
  const model = team?.agents.find((agent) => agent.kind === "lead")?.model ?? "";
  const provider = model.includes("/") ? model.split("/")[0] : "";
  if (query.isPending || (teamId && !team)) return null;
  return workerId ? (
    <Link
      to="/workers/$workerId"
      params={{ workerId }}
      hash={provider ? `provider-${provider}` : "logins"}
      className={linkClass}
      data-change-provider
    >
      <Trans>Change provider</Trans>
    </Link>
  ) : (
    <Link to="/workers" className={linkClass} data-change-provider>
      <Trans>Change provider</Trans>
    </Link>
  );
}
