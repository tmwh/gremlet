import { Trans } from "@lingui/react/macro";
import { createFileRoute } from "@tanstack/react-router";
import { ThisComputer } from "../desktop/this-computer";

export const Route = createFileRoute("/_workspace/this-computer")({
  component: () => (
    <section
      aria-labelledby="this-computer-title"
      className="mx-auto w-full max-w-3xl px-5 pt-9 pb-12 sm:px-9"
    >
      <h1
        id="this-computer-title"
        className="mb-6 font-display text-5xl tracking-tight max-[760px]:text-3xl"
      >
        <Trans>This computer</Trans>
      </h1>
      <ThisComputer />
    </section>
  ),
});
