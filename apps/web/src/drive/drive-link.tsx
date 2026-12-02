import { buttonVariants } from "@gremlet/ui/components/button";
import { cn } from "@gremlet/ui/lib/utils";
import { Link } from "@tanstack/react-router";
import type { ReactNode } from "react";

export type DriveSearch = { version?: number; history?: true; deleted?: true };

/** A link to a place in a Drive, by its address; `search` keeps the version, history and deleted switches. */
export function DriveLink({
  to,
  search,
  className,
  children,
  ...rest
}: {
  to: string;
  search?: DriveSearch;
  className?: string;
  children: ReactNode;
  "data-drive-folder"?: string;
  "data-drive-entry"?: string;
  "aria-current"?: "page";
}) {
  return (
    <Link to={to as never} search={(search ?? {}) as never} className={className} {...rest}>
      {children}
    </Link>
  );
}

export function LinkButton({
  to,
  search,
  variant = "outline",
  children,
}: {
  to: string;
  search?: DriveSearch;
  variant?: "outline" | "ghost" | "secondary";
  children: ReactNode;
}) {
  return (
    <DriveLink
      to={to}
      search={search}
      className={cn(buttonVariants({ variant, size: "sm" }), "max-[760px]:min-h-11")}
    >
      {children}
    </DriveLink>
  );
}
