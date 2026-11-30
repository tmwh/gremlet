import { useSyncExternalStore } from "react";

const mobileQuery = "(width < 48rem)";

function subscribe(notify: () => void) {
  const media = matchMedia(mobileQuery);
  media.addEventListener("change", notify);
  return () => media.removeEventListener("change", notify);
}

export function useIsMobile() {
  return useSyncExternalStore(
    subscribe,
    () => matchMedia(mobileQuery).matches,
    () => false,
  );
}
