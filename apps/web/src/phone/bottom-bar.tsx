import { useLingui } from "@lingui/react/macro";
import { Link, useRouterState } from "@tanstack/react-router";
import { NeedsCount } from "../inbox/needs-count";
import { useNotificationCount } from "../inbox/notifications-api";
import { surfaces } from "../surfaces";

const items = [surfaces.inbox, surfaces.issues, surfaces.teams, surfaces.workers, surfaces.more];
const underMore = ["/more", "/projects", "/usage", "/settings", "/design"];

export function BottomBar() {
  const { i18n, t } = useLingui();
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const needs = useNotificationCount().data?.action_required ?? 0;
  const current = (path: string) =>
    path === surfaces.more.path
      ? underMore.some((prefix) => pathname === prefix || pathname.startsWith(`${prefix}/`))
      : pathname === path || pathname.startsWith(`${path}/`);

  return (
    <nav
      aria-label={t`Sections`}
      className="fixed inset-x-0 bottom-0 z-40 border-t border-border bg-card/95 pb-[env(safe-area-inset-bottom)] backdrop-blur min-[760px]:hidden"
    >
      <ul className="grid grid-cols-5">
        {items.map(({ path, label, icon: Icon }) => (
          <li key={path}>
            <Link
              to={path}
              aria-current={current(path) ? "page" : undefined}
              className="flex min-h-14 flex-col items-center justify-center gap-0.5 px-1 text-[0.6875rem] font-medium text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset aria-[current=page]:text-foreground"
            >
              <span className="relative">
                <Icon aria-hidden className="size-5" />
                {path === surfaces.inbox.path && needs > 0 && (
                  <NeedsCount count={needs} className="absolute -top-1.5 left-3" />
                )}
              </span>
              <span className="max-w-full truncate">{i18n._(label)}</span>
            </Link>
          </li>
        ))}
      </ul>
    </nav>
  );
}
