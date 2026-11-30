import { Toaster } from "@gremlet/ui/components/sonner";
import { TooltipProvider } from "@gremlet/ui/components/tooltip";
import { Trans } from "@lingui/react/macro";
import { createRootRoute, Link, Outlet } from "@tanstack/react-router";
import { hostBridge } from "../host-bridge";

export const Route = createRootRoute({
  component: Root,
  notFoundComponent: NotFound,
});

function Root() {
  const skipLabel = <Trans>Skip to content</Trans>;
  const skipClass =
    "sr-only focus:not-sr-only focus:fixed focus:start-4 focus:top-4 focus:z-50 focus:rounded-md focus:bg-card focus:p-3";

  return (
    <TooltipProvider>
      {hostBridge.isDesktop() ? (
        <button
          type="button"
          className={skipClass}
          onClick={() => document.getElementById("main-content")?.focus()}
        >
          {skipLabel}
        </button>
      ) : (
        <a className={skipClass} href="#main-content">
          {skipLabel}
        </a>
      )}
      <Outlet />
      <Toaster />
    </TooltipProvider>
  );
}

function NotFound() {
  return (
    <main id="main-content" tabIndex={-1} className="mx-auto max-w-xl px-6 py-20">
      <h1 className="font-display text-4xl">
        <Trans>Page not found</Trans>
      </h1>
      <Link to="/inbox" className="mt-4 inline-block text-primary underline">
        <Trans>Go to inbox</Trans>
      </Link>
    </main>
  );
}
