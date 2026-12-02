import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import type { UseQueryResult } from "@tanstack/react-query";
import { useState } from "react";
import { type ModelPrice, useSetModelPrice } from "./usage-queries";

const field =
  "mt-1 block w-full rounded-md border border-input bg-background px-2 py-1.5 text-base text-foreground md:text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring";

function AddPrice() {
  const set = useSetModelPrice();
  const [provider, setProvider] = useState("");
  const [model, setModel] = useState("");
  const [input, setInput] = useState("");
  const [output, setOutput] = useState("");
  const [cached, setCached] = useState("");
  const ready = provider.trim() !== "" && model.trim() !== "" && input !== "" && output !== "";
  return (
    <form
      className="grid gap-3 rounded-xl border p-4 sm:grid-cols-2 lg:grid-cols-5"
      data-new-price
      onSubmit={(event) => {
        event.preventDefault();
        if (!ready) return;
        set.mutate(
          {
            provider: provider.trim(),
            model: model.trim(),
            input_per_mtok: Number(input),
            output_per_mtok: Number(output),
            cached_input_per_mtok: cached === "" ? null : Number(cached),
          },
          {
            onSuccess: () => {
              setModel("");
              setInput("");
              setOutput("");
              setCached("");
            },
          },
        );
      }}
    >
      <label className="text-xs text-muted-foreground">
        <Trans>Provider</Trans>
        <input
          className={field}
          value={provider}
          onChange={(event) => setProvider(event.target.value)}
        />
      </label>
      <label className="text-xs text-muted-foreground">
        <Trans>Model</Trans>
        <input className={field} value={model} onChange={(event) => setModel(event.target.value)} />
      </label>
      <label className="text-xs text-muted-foreground">
        <Trans>Input, $ per million tokens</Trans>
        <input
          type="number"
          min="0"
          step="any"
          className={field}
          value={input}
          onChange={(event) => setInput(event.target.value)}
        />
      </label>
      <label className="text-xs text-muted-foreground">
        <Trans>Output, $ per million tokens</Trans>
        <input
          type="number"
          min="0"
          step="any"
          className={field}
          value={output}
          onChange={(event) => setOutput(event.target.value)}
        />
      </label>
      <label className="text-xs text-muted-foreground">
        <Trans>Cached input (optional)</Trans>
        <input
          type="number"
          min="0"
          step="any"
          className={field}
          value={cached}
          onChange={(event) => setCached(event.target.value)}
        />
      </label>
      <div className="sm:col-span-2 lg:col-span-5">
        <Button type="submit" size="sm" disabled={!ready || set.isPending}>
          <Trans>Set price</Trans>
        </Button>
      </div>
      {set.isError && (
        <p role="alert" className="text-sm text-status-failed sm:col-span-2 lg:col-span-5">
          {set.error.message}
        </p>
      )}
    </form>
  );
}

/** The prices an admin sets: the estimate of a usage report with no cost of its own. None ship by default. */
export function PricesBlock({
  prices,
  admin,
}: {
  prices: UseQueryResult<ModelPrice[]>;
  admin: boolean;
}) {
  const { t } = useLingui();
  return (
    <section aria-label={t`Model prices`} className="space-y-3" data-prices>
      <h2 className="text-lg font-semibold">
        <Trans>Model prices</Trans>
      </h2>
      {prices.isError ? (
        <p role="alert" className="text-sm text-muted-foreground">
          <Trans>Could not load the prices.</Trans>
        </p>
      ) : !prices.data ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading…</Trans>
        </p>
      ) : prices.data.length === 0 ? (
        <p className="text-sm text-muted-foreground" data-prices-empty>
          <Trans>
            No prices are set. Money budgets work only after prices are set: usage with no price
            counts nothing toward them, and no default prices ship with Gremlet.
          </Trans>
        </p>
      ) : (
        <>
          <div className="hidden overflow-x-auto rounded-xl border sm:block">
            <table className="w-full min-w-[32rem] text-sm">
              <thead className="bg-muted/40 text-left text-xs text-muted-foreground">
                <tr>
                  <th scope="col" className="px-3 py-2 font-medium">
                    <Trans>Model</Trans>
                  </th>
                  <th scope="col" className="px-3 py-2 text-end font-medium">
                    <Trans>Input</Trans>
                  </th>
                  <th scope="col" className="px-3 py-2 text-end font-medium">
                    <Trans>Output</Trans>
                  </th>
                  <th scope="col" className="px-3 py-2 text-end font-medium">
                    <Trans>Cached input</Trans>
                  </th>
                  <th scope="col" className="px-3 py-2 font-medium">
                    <Trans>From</Trans>
                  </th>
                </tr>
              </thead>
              <tbody className="divide-y">
                {prices.data.map((price) => (
                  <tr key={price.id} data-price={price.id}>
                    <th scope="row" className="px-3 py-2 text-left font-medium wrap-anywhere">
                      {price.provider} / {price.model}
                    </th>
                    <td className="px-3 py-2 text-end tabular-nums">${price.input_per_mtok}</td>
                    <td className="px-3 py-2 text-end tabular-nums">${price.output_per_mtok}</td>
                    <td className="px-3 py-2 text-end tabular-nums">
                      ${price.cached_input_per_mtok}
                    </td>
                    <td className="px-3 py-2 text-xs text-muted-foreground">
                      {price.effective_from.slice(0, 10)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <ul className="grid gap-2 sm:hidden">
            {prices.data.map((price) => (
              <li
                key={price.id}
                data-price-card={price.id}
                className="rounded-xl border p-3 text-sm"
              >
                <p className="font-medium wrap-anywhere">
                  {price.provider} / {price.model}
                </p>
                <p className="mt-1 text-xs text-muted-foreground tabular-nums">
                  <Trans>
                    Input ${price.input_per_mtok} · output ${price.output_per_mtok} · cached $
                    {price.cached_input_per_mtok}
                  </Trans>
                </p>
              </li>
            ))}
          </ul>
        </>
      )}
      {admin ? (
        <AddPrice />
      ) : (
        <p className="text-sm text-muted-foreground">
          <Trans>An owner or an admin sets prices.</Trans>
        </p>
      )}
    </section>
  );
}
