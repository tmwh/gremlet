import { Card, CardContent } from "@gremlet/ui/components/card";
import { cn } from "@gremlet/ui/lib/utils";
import { Trans, useLingui } from "@lingui/react/macro";
import { Shapes } from "lucide-react";
import type { ReactNode } from "react";
import type { surfaces } from "./surfaces";

type Surface = (typeof surfaces)[keyof typeof surfaces];

export function SurfacePage({
  surface,
  detail,
  compact,
  children,
}: {
  surface: Surface;
  detail?: boolean;
  compact?: boolean;
  children?: ReactNode;
}) {
  const { i18n } = useLingui();

  return (
    <section
      aria-labelledby="surface-title"
      className={cn(
        "mx-auto w-full max-w-6xl px-5 pt-9 pb-12 sm:px-9 sm:pt-12 lg:px-12",
        detail && "max-[760px]:px-3 max-[760px]:pt-3",
      )}
    >
      <header
        className={cn(
          "mb-8 sm:mb-10",
          detail && "max-[760px]:sr-only",
          compact && "max-[760px]:mb-4",
        )}
      >
        <div
          className={cn(
            "mb-4 flex items-center gap-2.5 font-mono text-xs font-medium text-link section-label",
            compact && "max-[760px]:hidden",
          )}
        >
          <span className="h-px w-5 bg-link" aria-hidden />
          <Trans>Workspace</Trans>
        </div>
        <h1
          id="surface-title"
          className={cn(
            "font-display text-5xl leading-tight tracking-tight sm:text-6xl",
            compact && "max-[760px]:text-3xl",
          )}
        >
          {i18n._(surface.label)}
        </h1>
        <p
          className={cn(
            "mt-3 max-w-xl text-sm leading-6 text-muted-foreground sm:text-base",
            compact && "max-[760px]:hidden",
          )}
        >
          {i18n._(surface.description)}
        </p>
      </header>
      {children ?? <SurfaceEmptyState surface={surface} />}
    </section>
  );
}

export function SurfaceEmptyState({ surface }: { surface: Surface }) {
  const { i18n } = useLingui();
  return (
    <Card className="overflow-hidden border bg-card py-0 shadow-none ring-0">
      <CardContent className="relative flex min-h-80 flex-col items-center justify-center px-5 py-14 text-center sm:min-h-96">
        <div
          data-slot="mascot-placeholder"
          aria-hidden
          className="relative mb-6 grid size-20 place-items-center rounded-2xl border border-dashed border-ring/50 bg-accent/45 text-primary"
        >
          <Shapes className="size-8 stroke-[1.35]" />
        </div>
        <h2 className="font-display text-3xl tracking-tight">{i18n._(surface.emptyTitle)}</h2>
        <p className="mt-2 max-w-[35ch] text-sm leading-6 text-muted-foreground">
          {i18n._(surface.emptyBody)}
        </p>
      </CardContent>
    </Card>
  );
}
