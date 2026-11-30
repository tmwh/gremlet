import "@gremlet/ui/globals.css";
import { ThemeProvider } from "@gremlet/ui/gremlet/theme-provider";
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createHashHistory, createRouter, RouterProvider } from "@tanstack/react-router";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { DesktopSessionProvider } from "./desktop/session-provider";
import { hostBridge } from "./host-bridge";
import { syncDesktopInstanceUrl } from "./instance-config";
import { messages } from "./locales/en/messages.po";
import { registerBrowserPwa } from "./register-pwa";
import { routeTree } from "./routeTree.gen";

const i18n = setupI18n({ locale: "en", messages: { en: messages } });
const queryClient = new QueryClient();
const router = createRouter({
  routeTree,
  history: hostBridge.isDesktop() ? createHashHistory() : undefined,
  scrollRestoration: true,
});

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}

const root = document.getElementById("root");
if (!root) {
  throw new Error("index.html has no #root element");
}

const mount = () =>
  createRoot(root).render(
    <StrictMode>
      <I18nProvider i18n={i18n}>
        <ThemeProvider>
          <QueryClientProvider client={queryClient}>
            <DesktopSessionProvider>
              <RouterProvider router={router} />
            </DesktopSessionProvider>
          </QueryClientProvider>
        </ThemeProvider>
      </I18nProvider>
    </StrictMode>,
  );

if (hostBridge.isDesktop()) void syncDesktopInstanceUrl().finally(mount);
else mount();

void registerBrowserPwa();
