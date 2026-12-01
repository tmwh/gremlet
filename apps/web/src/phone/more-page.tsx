import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import {
  Bell,
  BellOff,
  ChartNoAxesColumn,
  ChevronRight,
  Component,
  FolderKanban,
  FolderOpen,
  KeyRound,
  LogOut,
  type LucideIcon,
  Settings,
  Smartphone,
} from "lucide-react";
import { type ReactNode, useState, useSyncExternalStore } from "react";
import { PauseControls } from "../company/orchestration/controls";
import { useCompany } from "../company/queries";
import { useInstallPrompt } from "../register-pwa";
import { ThemeMenu } from "../theme-menu";
import { useWebAuth } from "../web-auth";

const standaloneQuery = "(display-mode: standalone)";

function useInstalled() {
  return useSyncExternalStore(
    (notify) => {
      const media = matchMedia(standaloneQuery);
      media.addEventListener("change", notify);
      return () => media.removeEventListener("change", notify);
    },
    () =>
      matchMedia(standaloneQuery).matches ||
      (navigator as Navigator & { standalone?: boolean }).standalone === true,
  );
}

export function MorePage() {
  const { t } = useLingui();
  const company = useCompany();
  const auth = useWebAuth();
  const admin = company.role === "owner" || company.role === "admin";

  return (
    <section
      aria-labelledby="more-title"
      className="mx-auto w-full max-w-2xl px-4 pt-6 pb-10 sm:px-8"
    >
      <h1 id="more-title" className="mb-5 font-display text-3xl tracking-tight">
        <Trans>More</Trans>
      </h1>
      <Group label={t`Workspace`}>
        <LinkRow to="/projects" icon={FolderKanban} label={t`Projects`} />
        <LinkRow to="/drive" icon={FolderOpen} label={t`Drive`} />
        <LinkRow to="/usage" icon={ChartNoAxesColumn} label={t`Usage`} />
        <Row icon={BellOff} label={t`Notifications`}>
          <Trans>
            Not available yet: this instance has no notification service, so there are no
            notification rules to set.
          </Trans>
        </Row>
        <LinkRow
          to="/settings"
          icon={KeyRound}
          label={t`Accounts`}
          note={t`Harness sign-ins and API keys, in Settings`}
        />
        <LinkRow to="/settings" icon={Settings} label={t`Settings`} />
        <LinkRow to="/design" icon={Component} label={t`Design system`} />
      </Group>
      {company.scope && (
        <Group label={t`All teams`}>
          <div className="px-4 py-3">
            {admin ? (
              <PauseControls kind="organization" id="organization" name={t`all teams`} />
            ) : (
              <p className="text-sm text-muted-foreground">
                <Trans>Only owners and admins can pause every team at once.</Trans>
              </p>
            )}
          </div>
        </Group>
      )}
      <Group label={t`This device`}>
        <InstallRow />
        <Row icon={Bell} label={t`Push notifications`}>
          <Trans>
            Not available yet: this instance cannot send push. When it can, a push that needs you
            opens its issue. On an iPhone, add Gremlet to the Home Screen first.
          </Trans>
        </Row>
        <div className="flex min-h-11 items-center justify-between gap-3 px-4 py-2">
          <span className="text-sm font-medium">
            <Trans>Theme</Trans>
          </span>
          <ThemeMenu />
        </div>
        {auth?.state.kind === "signed-in" && <SignOutRow signOut={auth.signOut} />}
      </Group>
    </section>
  );
}

function Group({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section aria-label={label} className="mb-6">
      <h2 className="mb-2 px-1 font-mono text-[0.6875rem] tracking-[0.13em] text-muted-foreground uppercase">
        {label}
      </h2>
      <div className="divide-y divide-border overflow-hidden rounded-xl border border-border bg-card">
        {children}
      </div>
    </section>
  );
}

function LinkRow({
  to,
  icon: Icon,
  label,
  note,
}: {
  to: "/projects" | "/drive" | "/usage" | "/settings" | "/design";
  icon: LucideIcon;
  label: string;
  note?: string;
}) {
  return (
    <Link
      to={to}
      className="flex min-h-11 items-center gap-3 px-4 py-2.5 outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
    >
      <Icon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
      <span className="min-w-0 flex-1">
        <span className="block text-sm font-medium">{label}</span>
        {note && <span className="block text-xs text-muted-foreground">{note}</span>}
      </span>
      <ChevronRight aria-hidden className="size-4 shrink-0 text-muted-foreground" />
    </Link>
  );
}

function Row({
  icon: Icon,
  label,
  children,
}: {
  icon: LucideIcon;
  label: string;
  children: ReactNode;
}) {
  return (
    <div className="flex min-h-11 items-start gap-3 px-4 py-2.5">
      <Icon aria-hidden className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium">{label}</p>
        <p className="text-xs leading-5 text-muted-foreground">{children}</p>
      </div>
    </div>
  );
}

function InstallRow() {
  const { t } = useLingui();
  const installed = useInstalled();
  const install = useInstallPrompt();
  const iPhone = /iPhone|iPad|iPod/.test(navigator.userAgent);
  return (
    <div className="flex min-h-11 flex-wrap items-center gap-3 px-4 py-2.5">
      <Smartphone aria-hidden className="size-4 shrink-0 text-muted-foreground" />
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium">{t`Install the app`}</p>
        <p className="text-xs leading-5 text-muted-foreground">
          {installed ? (
            <Trans>Installed on this device.</Trans>
          ) : install ? (
            <Trans>Opens on its own, like any app on this device.</Trans>
          ) : iPhone ? (
            <Trans>In Safari, tap Share, then Add to Home Screen.</Trans>
          ) : !window.isSecureContext ? (
            <Trans>Installing needs HTTPS with a certificate this device trusts.</Trans>
          ) : (
            <Trans>Use your browser’s menu: Install app, or Add to Home Screen.</Trans>
          )}
        </p>
      </div>
      {!installed && install && (
        <Button size="sm" onClick={() => void install()}>
          <Trans>Install</Trans>
        </Button>
      )}
    </div>
  );
}

function SignOutRow({ signOut }: { signOut: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  return (
    <div className="px-4 py-2.5">
      <button
        type="button"
        disabled={busy}
        className="flex min-h-11 w-full items-center gap-3 text-start text-sm font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60"
        onClick={async () => {
          setBusy(true);
          setFailed(false);
          try {
            await signOut();
          } catch {
            setFailed(true);
          } finally {
            setBusy(false);
          }
        }}
      >
        <LogOut aria-hidden className="size-4 text-muted-foreground" />
        {busy ? <Trans>Signing out…</Trans> : <Trans>Sign out</Trans>}
      </button>
      {failed && (
        <p role="alert" className="text-xs text-destructive">
          <Trans>Could not sign out. Try again.</Trans>
        </p>
      )}
    </div>
  );
}
