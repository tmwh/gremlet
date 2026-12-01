/// <reference lib="webworker" />

import {
  cleanupOutdatedCaches,
  createHandlerBoundToURL,
  precacheAndRoute,
} from "workbox-precaching";
import { registerRoute } from "workbox-routing";
import { notificationFromPush } from "./push";

declare const self: ServiceWorkerGlobalScope & {
  __WB_MANIFEST: Parameters<typeof precacheAndRoute>[0];
};

cleanupOutdatedCaches();
precacheAndRoute(self.__WB_MANIFEST);

const serverPath =
  /^\/(?:api|v1|worker|mcp|oauth|\.well-known|healthz|readyz|livez|metrics|assets)(?:\/|$)/;
const filePath = /\/[^/]+\.[^/]+$/;

registerRoute(
  ({ request, url, sameOrigin }) =>
    sameOrigin &&
    request.mode === "navigate" &&
    !serverPath.test(url.pathname) &&
    !filePath.test(url.pathname),
  createHandlerBoundToURL("/index.html"),
);

self.addEventListener("push", (event) => {
  const { title, options } = notificationFromPush(event.data?.text(), self.location.origin);
  event.waitUntil(self.registration.showNotification(title, options));
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const url: unknown = event.notification.data?.url;
  event.waitUntil(open(typeof url === "string" && /^\/(?!\/)/.test(url) ? url : "/inbox"));
});

async function open(url: string) {
  const [window] = await self.clients.matchAll({ type: "window" });
  const shown = window ? await window.navigate(url).catch(() => null) : null;
  if (!shown) await self.clients.openWindow(url);
  else await shown.focus().catch(() => undefined);
}
