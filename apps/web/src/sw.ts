/// <reference lib="webworker" />

import {
  cleanupOutdatedCaches,
  createHandlerBoundToURL,
  precacheAndRoute,
} from "workbox-precaching";
import { registerRoute } from "workbox-routing";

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
