import { hostBridge } from "./host-bridge";

export async function registerBrowserPwa() {
  if (
    !import.meta.env.PROD ||
    hostBridge.isDesktop() ||
    !window.isSecureContext ||
    !("serviceWorker" in navigator)
  )
    return;

  try {
    await navigator.serviceWorker.register(`${import.meta.env.BASE_URL}sw.js`);
  } catch (error) {
    console.warn("Unable to register the Gremlet service worker.", error);
  }
}
