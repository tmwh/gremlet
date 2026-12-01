import { useSyncExternalStore } from "react";
import { hostBridge } from "./host-bridge";

type InstallPrompt = Event & { prompt(): Promise<void>; userChoice: Promise<{ outcome: string }> };

let installPrompt: InstallPrompt | null = null;
const listeners = new Set<() => void>();
const changed = () => {
  for (const listener of listeners) listener();
};

export async function registerBrowserPwa() {
  if (
    !import.meta.env.PROD ||
    hostBridge.isDesktop() ||
    !window.isSecureContext ||
    !("serviceWorker" in navigator)
  )
    return;

  window.addEventListener("beforeinstallprompt", (event) => {
    event.preventDefault();
    installPrompt = event as InstallPrompt;
    changed();
  });
  window.addEventListener("appinstalled", () => {
    installPrompt = null;
    changed();
  });

  try {
    await navigator.serviceWorker.register(`${import.meta.env.BASE_URL}sw.js`);
  } catch (error) {
    console.warn("Unable to register the Gremlet service worker.", error);
  }
}

export function useInstallPrompt() {
  const prompt = useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => installPrompt,
  );
  return prompt
    ? async () => {
        await prompt.prompt();
        const { outcome } = await prompt.userChoice;
        if (outcome === "accepted") {
          installPrompt = null;
          changed();
        }
      }
    : undefined;
}
