import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Input } from "@gremlet/ui/components/input";
import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { useCompany } from "../company/queries";

export type GitHubOutcome = { github?: string; reason?: string };

function answer<T>({ data, error }: { data?: T; error?: unknown }, failed: string): T {
  if (data !== undefined) return data;
  const detail = (error as { detail?: unknown } | undefined)?.detail;
  throw new Error(typeof detail === "string" && detail ? detail : failed);
}

function useGitHubApp() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("github-app"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return answer(
        await client.GET("/v1/github/app", { params: { header }, signal, cache: "no-store" }),
        "The GitHub App could not be read.",
      );
    },
  });
}

function useGitHubInstallations(enabled: boolean) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("github-installations"),
    enabled: Boolean(company.scope) && enabled,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return answer(
        await client.GET("/v1/github/installations", {
          params: { header },
          signal,
          cache: "no-store",
        }),
        "The installations could not be read.",
      ).items;
    },
  });
}

function postToGitHub(action: string, manifest: string) {
  const form = document.createElement("form");
  form.method = "post";
  form.action = action;
  const field = document.createElement("input");
  field.type = "hidden";
  field.name = "manifest";
  field.value = manifest;
  form.append(field);
  document.body.append(form);
  form.submit();
}

export function GitHubSettings({ outcome }: { outcome: GitHubOutcome }) {
  const { t, i18n } = useLingui();
  const company = useCompany();
  const app = useGitHubApp();
  const installations = useGitHubInstallations(Boolean(app.data?.app));
  const ownerId = useId();
  const [owner, setOwner] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const editable = company.role === "owner" || company.role === "admin";
  const date = new Intl.DateTimeFormat(i18n.locale, { dateStyle: "medium" });

  async function run(step: () => Promise<void>) {
    setBusy(true);
    setError("");
    try {
      await step();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : t`Something went wrong.`);
      setBusy(false);
    }
  }

  function create(event: FormEvent) {
    event.preventDefault();
    void run(async () => {
      const { client, header } = company.request();
      const form = answer(
        await client.POST("/v1/github/app", {
          params: { header },
          body: { organization: owner.trim() || null },
        }),
        t`The GitHub App could not be started.`,
      );
      postToGitHub(form.action_url, form.manifest);
    });
  }

  function install() {
    void run(async () => {
      const { client, header } = company.request();
      const link = answer(
        await client.POST("/v1/github/installations/connect", { params: { header }, body: {} }),
        t`The installation could not be started.`,
      );
      window.location.assign(link.install_url);
    });
  }
  const notice =
    outcome.github === "created"
      ? t`The GitHub App was created. Install it on the repositories your teams work on.`
      : outcome.github === "installed"
        ? t`The installation is connected to this organization.`
        : outcome.github === "failed"
          ? outcome.reason || t`GitHub setup did not finish.`
          : undefined;

  return (
    <section aria-labelledby={`${ownerId}-heading`} className="max-w-2xl space-y-4">
      <div className="space-y-1">
        <h2 id={`${ownerId}-heading`} className="text-base font-medium">
          <Trans>GitHub</Trans>
        </h2>
        <p className="text-sm text-muted-foreground">
          <Trans>
            One GitHub App serves the whole instance. Teams clone and push through short-lived
            tokens the platform mints for each run; no token is stored.
          </Trans>
        </p>
      </div>
      {notice && (
        <p
          role={outcome.github === "failed" ? "alert" : "status"}
          className="rounded-lg border border-border px-3 py-2 text-sm"
        >
          {notice}
        </p>
      )}
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
      {app.isPending ? null : app.isError ? (
        <p role="alert" className="text-sm text-destructive">
          {app.error.message}
        </p>
      ) : !app.data.served ? (
        <p className="text-sm text-muted-foreground">
          <Trans>This instance is not configured for GitHub.</Trans>
        </p>
      ) : !app.data.app ? (
        !app.data.can_create ? (
          <p className="text-sm text-muted-foreground">
            <Trans>
              The instance needs its public address (GREMLET_PUBLIC_URL) before GitHub can send the
              browser back to it.
            </Trans>
          </p>
        ) : editable ? (
          <form onSubmit={create} className="space-y-3">
            <div className="space-y-1">
              <label htmlFor={ownerId} className="text-sm font-medium">
                <Trans>GitHub organization that owns the App</Trans>
              </label>
              <Input
                id={ownerId}
                value={owner}
                onChange={(event) => setOwner(event.target.value)}
                placeholder={t`Leave empty for your own account`}
                autoComplete="off"
              />
            </div>
            <Button type="submit" disabled={busy}>
              <Trans>Create the GitHub App</Trans>
            </Button>
          </form>
        ) : (
          <p className="text-sm text-muted-foreground">
            <Trans>An owner or admin who administers the instance creates its GitHub App.</Trans>
          </p>
        )
      ) : (
        <div className="space-y-4">
          <p className="text-sm">
            <Trans>
              App{" "}
              <a href={app.data.app.html_url} className="font-medium underline">
                {app.data.app.name}
              </a>{" "}
              on {app.data.app.owner_login}
            </Trans>
          </p>
          <div className="space-y-2">
            <h3 className="text-sm font-medium">
              <Trans>Installations</Trans>
            </h3>
            {installations.isError ? (
              <p role="alert" className="text-sm text-destructive">
                {installations.error.message}
              </p>
            ) : installations.data?.length === 0 ? (
              <p className="text-sm text-muted-foreground">
                <Trans>This organization has not connected an installation yet.</Trans>
              </p>
            ) : (
              <ul className="divide-y divide-border rounded-lg border border-border">
                {installations.data?.map((installation) => (
                  <li key={installation.id} className="flex items-center gap-2 px-3 py-2 text-sm">
                    <span className="font-medium">{installation.account_login}</span>
                    <span className="text-muted-foreground">
                      {installation.repository_selection === "all"
                        ? t`all repositories`
                        : t`selected repositories`}
                      {" · "}
                      {t`connected ${date.format(new Date(installation.created_at))}`}
                    </span>
                    {installation.suspended ? (
                      <Badge variant="outline">
                        <Trans>Suspended</Trans>
                      </Badge>
                    ) : (
                      <Badge>
                        <Trans>Connected</Trans>
                      </Badge>
                    )}
                  </li>
                ))}
              </ul>
            )}
          </div>
          {editable && (
            <Button type="button" onClick={install} disabled={busy}>
              <Trans>Install on GitHub</Trans>
            </Button>
          )}
        </div>
      )}
    </section>
  );
}
