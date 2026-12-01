import { cn } from "@gremlet/ui/lib/utils";
import { Plural } from "@lingui/react/macro";

export function NeedsCount({ count, className }: { count: number; className?: string }) {
  return (
    <span
      data-needs-count={count}
      className={cn(
        "inline-flex h-5 min-w-5 items-center justify-center rounded-full bg-status-needs-you px-1.5 text-[0.6875rem] font-semibold text-background tabular-nums",
        className,
      )}
    >
      <span aria-hidden>{count > 99 ? "99+" : count}</span>
      <span className="sr-only">
        <Plural value={count} one="# needs you" other="# need you" />
      </span>
    </span>
  );
}
