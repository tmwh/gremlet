import { Trans } from "@lingui/react/macro";
import { createFileRoute } from "@tanstack/react-router";
import { useCompany } from "../company/queries";
import { PairComputer } from "../workers/add-worker-dialog";

export const Route = createFileRoute("/_workspace/workers/pair")({
  validateSearch: (search): { code?: string } =>
    typeof search.code === "string" && search.code.trim() ? { code: search.code.trim() } : {},
  component: PairRoute,
});

function PairRoute() {
  const { code } = Route.useSearch();
  const { scope } = useCompany();
  return (
    <section
      aria-labelledby="pair-title"
      className="mx-auto w-full max-w-2xl space-y-6 px-5 py-9 sm:px-9 sm:py-12"
    >
      <h1 id="pair-title" className="font-display text-5xl tracking-tight max-[760px]:text-3xl">
        <Trans>Pair a computer</Trans>
      </h1>
      {scope ? (
        <div className="rounded-xl border bg-card p-4 sm:p-5">
          <PairComputer origin={scope[1]} initialCode={code} />
        </div>
      ) : null}
    </section>
  );
}
