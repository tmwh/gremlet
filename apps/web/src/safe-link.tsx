import type { AnchorHTMLAttributes } from "react";

// The one way a URL from data becomes a link or a navigation: only http and https, and paths
// on this origin, are let through; anything else (javascript:, data:, blob:, a malformed
// value) gives undefined, and the caller shows text instead of a link.
export function safeHref(value: string | null | undefined, base = window.location.origin) {
  if (!value) return undefined;
  try {
    const url = new URL(value, base);
    return url.protocol === "https:" || url.protocol === "http:" ? url.href : undefined;
  } catch {
    return undefined;
  }
}

// A link to a URL from data: an anchor when safeHref lets it through, its text otherwise.
export function SafeLink({
  href,
  children,
  ...props
}: Omit<AnchorHTMLAttributes<HTMLAnchorElement>, "href"> & { href: string | null | undefined }) {
  const target = safeHref(href);
  if (!target) return <span className={props.className}>{children}</span>;
  return (
    <a {...props} href={target} rel={props.target === "_blank" ? "noopener noreferrer" : props.rel}>
      {children}
    </a>
  );
}

// Leaves the app for a URL from data. False, and no navigation, when safeHref refuses it.
export function navigateAway(value: string | null | undefined) {
  const target = safeHref(value);
  if (target) window.location.assign(target);
  return Boolean(target);
}
