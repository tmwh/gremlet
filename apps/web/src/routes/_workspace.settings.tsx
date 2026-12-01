import { Trans, useLingui } from "@lingui/react/macro";
import { createFileRoute, Link, Outlet, useRouterState } from "@tanstack/react-router";
import { useEffect, useRef } from "react";
import { useCompany } from "../company/queries";
import { SurfacePage } from "../surface-page";
import { surfaces } from "../surfaces";

export const Route = createFileRoute("/_workspace/settings")({
  component: SettingsLayout,
});

const sectionClass =
  "inline-flex min-h-11 shrink-0 items-center rounded-full border border-border px-3 text-sm whitespace-nowrap outline-none sm:min-h-8 hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring aria-[current=page]:border-foreground aria-[current=page]:bg-accent aria-[current=page]:font-medium";

function SettingsLayout() {
  const { t } = useLingui();
  const { scope } = useCompany();
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const pills = useRef<HTMLUListElement>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the current pill changes with the path
  useEffect(() => {
    pills.current
      ?.querySelector('[aria-current="page"]')
      ?.scrollIntoView({ inline: "center", block: "nearest" });
  }, [pathname, scope]);
  return (
    <SurfacePage surface={surfaces.settings}>
      {scope && (
        <div className="space-y-5">
          <nav aria-label={t`Settings sections`}>
            <ul
              ref={pills}
              data-scrolls-sideways
              className="-mx-5 flex gap-2 overflow-x-auto px-5 pb-1 sm:mx-0 sm:flex-wrap sm:overflow-visible sm:px-0"
            >
              <li>
                <Link to="/settings" activeOptions={{ exact: true }} className={sectionClass}>
                  <Trans>Secrets</Trans>
                </Link>
              </li>
              <li>
                <Link to="/settings/members" className={sectionClass}>
                  <Trans>Members</Trans>
                </Link>
              </li>
              <li>
                <Link to="/settings/tokens" className={sectionClass}>
                  <Trans>Tokens</Trans>
                </Link>
              </li>
              <li>
                <Link to="/settings/api-keys" className={sectionClass}>
                  <Trans>API keys</Trans>
                </Link>
              </li>
              <li>
                <Link to="/settings/github" className={sectionClass}>
                  <Trans>GitHub</Trans>
                </Link>
              </li>
              <li>
                <Link to="/settings/templates" className={sectionClass}>
                  <Trans>Team templates</Trans>
                </Link>
              </li>
              <li>
                <Link to="/settings/hiring" className={sectionClass}>
                  <Trans>Hiring policy</Trans>
                </Link>
              </li>
              <li>
                <Link to="/settings/approvals" className={sectionClass}>
                  <Trans>Approvals</Trans>
                </Link>
              </li>
              <li>
                <Link to="/settings/guards" className={sectionClass}>
                  <Trans>Run guards</Trans>
                </Link>
              </li>
              <li>
                <Link to="/settings/rules" className={sectionClass}>
                  <Trans>Rules</Trans>
                </Link>
              </li>
              <li>
                <Link to="/settings/notifications" className={sectionClass}>
                  <Trans>Notifications</Trans>
                </Link>
              </li>
              <li>
                <Link to="/settings/security" className={sectionClass}>
                  <Trans>Security</Trans>
                </Link>
              </li>
            </ul>
          </nav>
          <Outlet />
        </div>
      )}
    </SurfacePage>
  );
}
