import { productName } from "@gremlet/domain";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarInset,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarProvider,
  SidebarTrigger,
  useSidebar,
} from "@gremlet/ui/components/sidebar";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link, Outlet, useRouterState } from "@tanstack/react-router";
import { Component, Laptop, LogIn, LogOut } from "lucide-react";
import { useState } from "react";
import { hostBridge } from "./host-bridge";
import { surfaces } from "./surfaces";
import { ThemeMenu } from "./theme-menu";
import { useWebAuth } from "./web-auth";

const groups = [
  { label: msg`Work`, items: [surfaces.inbox, surfaces.issues, surfaces.teams, surfaces.projects] },
  { label: msg`Manage`, items: [surfaces.workers, surfaces.usage, surfaces.settings] },
  ...(hostBridge.isDesktop()
    ? [
        {
          label: msg`Desktop`,
          items: [{ path: "/this-computer", label: msg`This computer`, icon: Laptop }],
        },
      ]
    : []),
];

function WorkspaceNavigation() {
  const auth = useWebAuth();
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const { setOpenMobile } = useSidebar();
  const { i18n, t } = useLingui();
  const closeMobile = () => setOpenMobile(false);

  return (
    <Sidebar className="border-sidebar-border">
      <SidebarHeader className="mb-4 gap-0 px-4 pt-4">
        <Link
          to="/inbox"
          onClick={closeMobile}
          className="flex items-center gap-3 rounded-lg px-2 py-2"
        >
          <img src="/favicon.svg" alt="" width="36" height="36" className="rounded-lg" />
          <span className="min-w-0">
            <span className="block text-base font-semibold tracking-tight">{productName}</span>
            <span className="block font-mono text-[0.625rem] tracking-[0.14em] text-muted-foreground uppercase">
              <Trans>Agent workspace</Trans>
            </span>
          </span>
        </Link>
      </SidebarHeader>
      <SidebarContent className="gap-5">
        <nav aria-label={t`Workspace navigation`}>
          {groups.map(({ label, items }) => (
            <SidebarGroup key={label.id} className="px-4 not-first:mt-3">
              <SidebarGroupLabel className="h-7 px-2 font-mono text-[0.6875rem] tracking-[0.13em] text-muted-foreground uppercase">
                {i18n._(label)}
              </SidebarGroupLabel>
              <SidebarGroupContent>
                <SidebarMenu className="gap-1">
                  {items.map(({ path, label, icon: Icon }) => (
                    <SidebarMenuItem key={path}>
                      <SidebarMenuButton
                        className="h-9 gap-3 px-2.5"
                        isActive={pathname === path}
                        render={<Link to={path} onClick={closeMobile} />}
                      >
                        <Icon aria-hidden />
                        <span>{i18n._(label)}</span>
                      </SidebarMenuButton>
                    </SidebarMenuItem>
                  ))}
                </SidebarMenu>
              </SidebarGroupContent>
            </SidebarGroup>
          ))}
        </nav>
      </SidebarContent>
      <SidebarFooter className="mx-4 mb-4 gap-2 border-t border-sidebar-border px-0 pt-3">
        <SidebarMenu>
          <SidebarMenuItem>
            <SidebarMenuButton
              className="h-9 gap-3 px-2.5"
              isActive={pathname === "/design"}
              render={<Link to="/design" onClick={closeMobile} />}
            >
              <Component aria-hidden />
              <span>
                <Trans>Design system</Trans>
              </span>
            </SidebarMenuButton>
          </SidebarMenuItem>
          {hostBridge.isDesktop() ? null : auth?.state.kind === "signed-in" ? (
            <SignOutItem signOut={auth.signOut} />
          ) : (
            <SidebarMenuItem>
              <SidebarMenuButton
                className="h-9 gap-3 px-2.5"
                render={<Link to="/sign-in" onClick={closeMobile} />}
              >
                <LogIn aria-hidden />
                <span>
                  <Trans>Sign in</Trans>
                </span>
              </SidebarMenuButton>
            </SidebarMenuItem>
          )}
        </SidebarMenu>
      </SidebarFooter>
    </Sidebar>
  );
}

export function Workspace() {
  const auth = useWebAuth();
  const organization =
    auth?.state.kind === "signed-in" ? auth.state.info.organizations[0] : undefined;
  return (
    <SidebarProvider>
      <WorkspaceNavigation />
      <SidebarInset id="main-content" tabIndex={-1} className="min-w-0">
        <header className="flex h-15 items-center justify-between gap-4 border-b bg-card/55 px-4 sm:px-7">
          <div className="flex min-w-0 items-center gap-3">
            <SidebarTrigger />
            <div className="h-4 w-px bg-border" aria-hidden />
            <span className="truncate text-sm font-medium">
              {organization?.name ?? <Trans>Workspace</Trans>}
            </span>
          </div>
          <ThemeMenu />
        </header>
        <Outlet />
      </SidebarInset>
    </SidebarProvider>
  );
}

function SignOutItem({ signOut }: { signOut: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  return (
    <SidebarMenuItem>
      <SidebarMenuButton
        type="button"
        className="h-9 gap-3 px-2.5"
        disabled={busy}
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
        <LogOut aria-hidden />
        <span>{busy ? <Trans>Signing out…</Trans> : <Trans>Sign out</Trans>}</span>
      </SidebarMenuButton>
      {failed && (
        <p className="px-2.5 text-xs text-destructive" role="alert">
          <Trans>Could not sign out. Try again.</Trans>
        </p>
      )}
    </SidebarMenuItem>
  );
}
