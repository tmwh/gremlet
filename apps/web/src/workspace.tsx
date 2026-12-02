import { productName } from "@gremlet/domain";
import { Button, buttonVariants } from "@gremlet/ui/components/button";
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
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Link,
  Outlet,
  useNavigate,
  useParams,
  useRouterState,
  useSearch,
} from "@tanstack/react-router";
import {
  ArrowLeft,
  ChevronDown,
  ChevronRight,
  Component,
  Folder,
  GitBranch,
  Laptop,
  LogIn,
  LogOut,
  Pause,
  Plus,
  Rocket,
  Search,
  Users,
} from "lucide-react";
import { useContext, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { ApiSessionContext } from "./api-session";
import { result, type Team, useCompany, useProjects, useTeams } from "./company/queries";
import { reportingOrder } from "./company/tree";
import { DesktopAttention } from "./desktop/attention";
import { hostBridge } from "./host-bridge";
import { NeedsCount } from "./inbox/needs-count";
import { useNotificationCount } from "./inbox/notifications-api";
import { useMembers } from "./issue-view/queries";
import { CommandPalette } from "./issues/command-palette";
import { NewIssueDialog, type NewIssueDraft } from "./issues/new-issue-dialog";
import { BottomBar } from "./phone/bottom-bar";
import { surfaces } from "./surfaces";
import { ThemeMenu } from "./theme-menu";
import { useWebAuth } from "./web-auth";
import { useChecklist } from "./welcome/checklist-queries";

const getStarted = { path: "/welcome", label: msg`Get started`, icon: Rocket };

const groups = [
  {
    label: msg`Work`,
    items: [surfaces.inbox, surfaces.issues, surfaces.teams, surfaces.projects, surfaces.drive],
  },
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
  const needs = useNotificationCount().data?.action_required ?? 0;
  const checklist = useChecklist();
  const showGetStarted = checklist.applies && checklist.loaded && !checklist.complete;
  const role = useCompany().role;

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
        <nav aria-label={t`Workspace navigation`} className="flex min-h-0 flex-1 flex-col">
          {groups.map(({ label, items }, index) => (
            <SidebarGroup
              key={label.id}
              className={`px-4 not-first:mt-3 ${index === 0 ? "min-h-0" : "shrink-0"}`}
            >
              <SidebarGroupLabel className="h-7 px-2 font-mono text-[0.6875rem] tracking-[0.13em] text-muted-foreground uppercase">
                {i18n._(label)}
              </SidebarGroupLabel>
              <SidebarGroupContent>
                <SidebarMenu className="gap-1">
                  {(index === 0 && showGetStarted ? [getStarted, ...items] : items).map(
                    ({ path, label, icon: Icon }) => (
                      <SidebarMenuItem key={path}>
                        <SidebarMenuButton
                          className="h-9 gap-3 px-2.5"
                          isActive={pathname === path || pathname.startsWith(`${path}/`)}
                          render={<Link to={path} onClick={closeMobile} />}
                        >
                          <Icon aria-hidden />
                          <span>{i18n._(label)}</span>
                          {path === surfaces.inbox.path && needs > 0 && (
                            <NeedsCount count={needs} className="ml-auto" />
                          )}
                        </SidebarMenuButton>
                      </SidebarMenuItem>
                    ),
                  )}
                </SidebarMenu>
              </SidebarGroupContent>
              {index === 0 && <ProjectNavigation pathname={pathname} closeMobile={closeMobile} />}
            </SidebarGroup>
          ))}
        </nav>
      </SidebarContent>
      <SidebarFooter className="mx-4 mb-4 gap-2 border-t border-sidebar-border px-0 pt-3">
        <SidebarMenu>
          {(role === "owner" || role === "admin") && (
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
          )}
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

function ProjectNavigation({
  pathname,
  closeMobile,
}: {
  pathname: string;
  closeMobile: () => void;
}) {
  const projects = useProjects();
  const teams = useTeams();
  const { t } = useLingui();
  const [collapsed, setCollapsed] = useState<Set<string>>(() => new Set());
  const projectTeams = new Map<string, Team[]>();
  for (const team of teams.data ?? []) {
    const rows = projectTeams.get(team.project_id) ?? [];
    rows.push(team);
    projectTeams.set(team.project_id, rows);
  }
  if (!projects.data?.length) return null;
  return (
    <SidebarGroupContent
      className="mt-2 min-h-0 overflow-y-auto border-t border-sidebar-border pt-2"
      data-project-navigation
    >
      <SidebarMenu>
        {projects.data.map((project) => {
          const rows = reportingOrder(projectTeams.get(project.id) ?? []);
          const open = !collapsed.has(project.id);
          const Chevron = open ? ChevronDown : ChevronRight;
          const Icon = project.repositories.length ? GitBranch : Folder;
          const branchId = `sidebar-${project.id}`;
          const name = project.name;
          return (
            <SidebarMenuItem key={project.id}>
              <div className="flex items-center gap-1">
                <SidebarMenuButton
                  isActive={pathname === `/projects/${project.id}`}
                  render={
                    <Link
                      to="/projects/$projectId"
                      params={{ projectId: project.id }}
                      onClick={closeMobile}
                    />
                  }
                >
                  <Icon aria-hidden />
                  <span>{name}</span>
                </SidebarMenuButton>
                {rows.length > 0 && (
                  <button
                    type="button"
                    className="grid size-7 shrink-0 place-items-center rounded-md text-sidebar-foreground hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-sidebar-ring"
                    aria-label={open ? t`Collapse teams in ${name}` : t`Expand teams in ${name}`}
                    aria-expanded={open}
                    aria-controls={branchId}
                    onClick={() =>
                      setCollapsed((previous) => {
                        const next = new Set(previous);
                        if (next.has(project.id)) next.delete(project.id);
                        else next.add(project.id);
                        return next;
                      })
                    }
                  >
                    <Chevron className="size-3.5" aria-hidden />
                  </button>
                )}
              </div>
              {rows.length > 0 && (
                <SidebarMenu id={branchId} hidden={!open} className="pl-2">
                  {rows.map(({ team, depth }) => (
                    <SidebarMenuItem
                      key={team.id}
                      style={{ paddingInlineStart: `${Math.min(depth, 8) * 0.65}rem` }}
                    >
                      <SidebarMenuButton
                        isActive={pathname === `/teams/${team.id}`}
                        render={
                          <Link
                            to="/teams/$teamId"
                            params={{ teamId: team.id }}
                            onClick={closeMobile}
                          />
                        }
                      >
                        <Users aria-hidden />
                        <span>{team.name}</span>
                      </SidebarMenuButton>
                    </SidebarMenuItem>
                  ))}
                </SidebarMenu>
              )}
            </SidebarMenuItem>
          );
        })}
      </SidebarMenu>
    </SidebarGroupContent>
  );
}

export function Workspace() {
  const auth = useWebAuth();
  const session = useContext(ApiSessionContext);
  const { t } = useLingui();
  const navigate = useNavigate();
  const { dialog } = useSearch({ from: "/_workspace" });
  const { projectId, teamId } = useParams({ strict: false });
  const [draft, setDraft] = useState<NewIssueDraft>({});
  const opener = useRef<HTMLElement | null>(null);
  const organization =
    auth?.state.kind === "signed-in" ? auth.state.info.organizations[0] : undefined;

  function show(next: "palette" | "new-issue", text?: string) {
    if (!session) return;
    if (!dialog)
      opener.current =
        document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (next === "new-issue") setDraft({ text, projectId, teamId });
    void navigate({
      to: ".",
      search: (previous) => ({ ...previous, dialog: next }),
      replace: true,
    });
  }

  function closeDialog() {
    setDraft({});
    void navigate({
      to: ".",
      search: ({ dialog: _closed, ...previous }) => previous,
      replace: true,
    }).then(() => requestAnimationFrame(() => opener.current?.focus()));
  }

  const handleShortcut = useEffectEvent((event: KeyboardEvent) => {
    if (
      !session ||
      dialog ||
      event.defaultPrevented ||
      event.isComposing ||
      event.repeat ||
      document.querySelector('[role="dialog"], [role="alertdialog"], [role="menu"]')
    )
      return;
    const key = event.key.toLowerCase();
    if ((event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey && key === "k") {
      event.preventDefault();
      show("palette");
      return;
    }
    const target = event.target;
    if (
      target instanceof HTMLElement &&
      (target.isContentEditable || target.closest("input, textarea, select, [role='textbox']"))
    )
      return;
    if (!event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey && key === "c") {
      event.preventDefault();
      show("new-issue");
    }
  });
  useLayoutEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => handleShortcut(event);
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);

  return (
    <SidebarProvider>
      <WorkspaceNavigation />
      <SidebarInset
        id="main-content"
        tabIndex={-1}
        className="min-w-0 max-[760px]:pb-[calc(3.5rem+env(safe-area-inset-bottom))]"
      >
        <header className="flex h-13 items-center justify-between gap-4 border-b bg-card/55 px-4 max-[760px]:gap-2 max-[760px]:px-3 min-[760px]:h-15 sm:px-7">
          <div className="flex min-w-0 items-center gap-3 max-[760px]:gap-2">
            <PhoneBack />
            <SidebarTrigger className="max-[760px]:hidden" />
            <div className="h-4 w-px bg-border max-[760px]:hidden" aria-hidden />
            <span className="truncate text-sm font-medium">
              {organization?.name ?? <Trans>Workspace</Trans>}
            </span>
          </div>
          <div className="flex shrink-0 items-center gap-2 max-[760px]:gap-1">
            {session && (
              <>
                <Button
                  variant="outline"
                  size="icon-sm"
                  className="max-[760px]:size-11"
                  aria-label={t`Command palette`}
                  aria-keyshortcuts="Meta+K Control+K"
                  title={t`Command palette`}
                  onClick={() => show("palette")}
                >
                  <Search aria-hidden />
                </Button>
                <Button
                  size="sm"
                  className="max-[760px]:size-11 max-[760px]:px-0"
                  aria-keyshortcuts="C"
                  onClick={() => show("new-issue")}
                >
                  <Plus aria-hidden />
                  <span className="max-[760px]:sr-only">
                    <Trans>New issue</Trans>
                  </span>
                </Button>
              </>
            )}
            <ThemeMenu phoneIconOnly />
          </div>
        </header>
        {session && <PausedBanner />}
        <Outlet />
      </SidebarInset>
      <BottomBar />
      {session && hostBridge.isDesktop() && <DesktopAttention />}
      {session && dialog === "palette" && (
        <CommandPalette
          onClose={closeDialog}
          onNewIssue={(text) => show("new-issue", text)}
          onSelectIssue={(issue) => void navigate({ to: "/issues", search: { issue: issue.key } })}
        />
      )}
      {session && dialog === "new-issue" && (
        <NewIssueDialog
          draft={{ projectId, teamId, ...draft }}
          onClose={closeDialog}
          onCreated={(issue) => void navigate({ to: "/issues", search: { issue: issue.key } })}
        />
      )}
    </SidebarProvider>
  );
}

function backTarget(pathname: string, issue: unknown) {
  if (pathname === "/issues") return issue ? "/issues" : undefined;
  if (pathname.startsWith("/teams/")) return "/teams";
  if (pathname.startsWith("/workers/")) return "/workers";
  if (pathname.startsWith("/projects/")) return "/projects";
  if (pathname.startsWith("/drive")) return "/more";
  if (["/projects", "/usage", "/settings", "/design"].includes(pathname)) return "/more";
  return undefined;
}

function PhoneBack() {
  const { t } = useLingui();
  const target = useRouterState({
    select: ({ location }) =>
      backTarget(location.pathname, (location.search as { issue?: unknown }).issue),
  });
  if (!target) return null;
  return (
    <Link
      to={target}
      aria-label={t`Back`}
      className={buttonVariants({
        variant: "ghost",
        size: "icon",
        className: "size-11 min-[760px]:hidden",
      })}
    >
      <ArrowLeft aria-hidden />
    </Link>
  );
}

function PausedBanner() {
  const { t, i18n } = useLingui();
  const company = useCompany();
  const session = useContext(ApiSessionContext);
  const cache = useQueryClient();
  const members = useMembers();
  const holds = useQuery({
    queryKey: company.key("orchestration", "holds", "organization", "banner"),
    enabled: Boolean(company.scope),
    retry: false,
    refetchInterval: 30_000,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/holds", { params: { header, query: { limit: 100 } }, signal }),
      );
      return items.filter((hold) => hold.scope_type === "organization" && !hold.released_at);
    },
  });
  const resume = useMutation({
    mutationFn: async (id: string) => {
      const { client, header } = company.request();
      return result(
        await client.POST("/v1/holds/{hold_id}/release", {
          params: { header, path: { hold_id: id } },
          body: {},
        }),
      );
    },
    onSettled: () => cache.invalidateQueries({ queryKey: company.key("orchestration") }),
  });
  const hold = holds.data?.[0];
  if (!hold) return null;
  const by = hold.set_by_member_id;
  const who = !by
    ? t`Someone`
    : by === session?.memberId
      ? t`You`
      : (members.data?.find((member) => member.id === by)?.name ?? t`A member`);
  const when = i18n.date(new Date(hold.created_at), { dateStyle: "medium", timeStyle: "short" });
  const admin = company.role === "owner" || company.role === "admin";
  return (
    <div
      role="status"
      className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b border-border bg-muted px-4 py-2.5 text-sm sm:px-7"
    >
      <Pause aria-hidden className="size-4 shrink-0" />
      <p className="min-w-0 flex-1 max-[760px]:basis-[calc(100%-1.75rem)]">
        <Trans>
          All teams are paused. {who} paused them on {when}. Nothing new starts until someone
          resumes them.
        </Trans>
      </p>
      {admin && (
        <Button
          size="sm"
          variant="outline"
          className="max-[760px]:ms-7"
          disabled={resume.isPending}
          onClick={() => resume.mutate(hold.id)}
        >
          <Trans>Resume all teams</Trans>
        </Button>
      )}
      {resume.isError && (
        <p role="alert" className="w-full text-destructive">
          <Trans>Could not resume the teams. Try again.</Trans>
        </p>
      )}
    </div>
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
