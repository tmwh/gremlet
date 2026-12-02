import { Input } from "@gremlet/ui/components/input";
import { Label } from "@gremlet/ui/components/label";
import { Trans } from "@lingui/react/macro";
import { createFileRoute, Navigate } from "@tanstack/react-router";
import { useState } from "react";
import { AuthForm, AuthPage, AuthStatus } from "../auth-page";
import { useWebAuth } from "../web-auth";

export const Route = createFileRoute("/setup")({ component: Setup });

const words = (name: string) =>
  name
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter(Boolean);

const slugFrom = (name: string) => words(name).join("-");

function prefixFrom(name: string) {
  const parts = words(name);
  const letters =
    parts.length > 1 ? parts.map((part) => part[0]).join("") : (parts[0] ?? "").slice(0, 3);
  return letters
    .toUpperCase()
    .replace(/^[0-9]+/, "")
    .slice(0, 10);
}

function Setup() {
  const auth = useWebAuth();
  const [organization, setOrganization] = useState("");
  const [slug, setSlug] = useState<string>();
  const [prefix, setPrefix] = useState<string>();
  if (!auth) return <Navigate to="/sign-in" replace />;
  if (auth.state.kind === "signed-in") return <Navigate to="/welcome" replace />;
  if (auth.state.kind === "signed-out") return <Navigate to="/sign-in" replace />;
  if (auth.state.kind !== "setup") {
    return <AuthStatus offline={auth.state.kind === "error"} retry={auth.retry} />;
  }

  return (
    <AuthPage
      title={<Trans>Set up Gremlet</Trans>}
      description={
        <Trans>
          Use the one-time code from the server log to create the first administrator and
          organization.
        </Trans>
      }
    >
      <AuthForm
        action={<Trans>Create workspace</Trans>}
        onSubmit={(fields) =>
          auth.setUp({
            setup_code: String(fields.get("code") ?? "").trim(),
            email: String(fields.get("email") ?? "").trim(),
            name: String(fields.get("name") ?? "").trim(),
            password: String(fields.get("password") ?? ""),
            organization: {
              name: String(fields.get("organization-name") ?? "").trim(),
              slug: String(fields.get("organization-slug") ?? "").trim(),
              issue_prefix: String(fields.get("issue-prefix") ?? "").trim(),
            },
          })
        }
      >
        <div className="space-y-2">
          <Label htmlFor="setup-code">
            <Trans>Setup code</Trans>
          </Label>
          <Input id="setup-code" name="code" type="password" autoComplete="off" required />
        </div>
        <div className="space-y-3 border-t pt-4">
          <h2 className="text-sm font-semibold">
            <Trans>Administrator</Trans>
          </h2>
          <div className="space-y-2">
            <Label htmlFor="setup-name">
              <Trans>Full name</Trans>
            </Label>
            <Input id="setup-name" name="name" autoComplete="name" maxLength={200} required />
          </div>
          <div className="space-y-2">
            <Label htmlFor="setup-email">
              <Trans>Email</Trans>
            </Label>
            <Input id="setup-email" name="email" type="email" autoComplete="username" required />
          </div>
          <div className="space-y-2">
            <Label htmlFor="setup-password">
              <Trans>Password</Trans>
            </Label>
            <Input
              id="setup-password"
              name="password"
              type="password"
              autoComplete="new-password"
              minLength={10}
              maxLength={1024}
              aria-describedby="setup-password-hint"
              required
            />
            <p id="setup-password-hint" className="text-xs text-muted-foreground">
              <Trans>Use at least 10 characters.</Trans>
            </p>
          </div>
        </div>
        <div className="space-y-3 border-t pt-4">
          <h2 className="text-sm font-semibold">
            <Trans>Organization</Trans>
          </h2>
          <div className="space-y-2">
            <Label htmlFor="organization-name">
              <Trans>Organization name</Trans>
            </Label>
            <Input
              id="organization-name"
              name="organization-name"
              autoComplete="organization"
              maxLength={200}
              value={organization}
              onChange={(event) => setOrganization(event.target.value)}
              required
            />
          </div>
          <div className="space-y-2">
            <Label htmlFor="organization-slug">
              <Trans>Organization slug</Trans>
            </Label>
            <Input
              id="organization-slug"
              name="organization-slug"
              pattern="[a-z0-9]+(?:-[a-z0-9]+)*"
              value={slug ?? slugFrom(organization)}
              onChange={(event) => setSlug(event.target.value)}
              aria-describedby="organization-slug-hint"
              required
            />
            <p id="organization-slug-hint" className="text-xs text-muted-foreground">
              <Trans>Use lowercase letters, numbers, and hyphens.</Trans>
            </p>
          </div>
          <div className="space-y-2">
            <Label htmlFor="issue-prefix">
              <Trans>Issue key prefix</Trans>
            </Label>
            <Input
              id="issue-prefix"
              name="issue-prefix"
              pattern="[A-Z][A-Z0-9]{0,9}"
              maxLength={10}
              value={prefix ?? prefixFrom(organization)}
              onChange={(event) => setPrefix(event.target.value)}
              aria-describedby="issue-prefix-hint"
              required
            />
            <p id="issue-prefix-hint" className="text-xs text-muted-foreground">
              <Trans>Start with a capital letter, like OPS.</Trans>
            </p>
          </div>
        </div>
      </AuthForm>
    </AuthPage>
  );
}
