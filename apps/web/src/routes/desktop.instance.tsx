import { productName } from "@gremlet/domain";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@gremlet/ui/components/card";
import { Trans, useLingui } from "@lingui/react/macro";
import { createFileRoute, redirect, useNavigate } from "@tanstack/react-router";
import { InstanceForm } from "../desktop/instance-form";
import { hostBridge } from "../host-bridge";

export const Route = createFileRoute("/desktop/instance")({
  beforeLoad: () => {
    if (!hostBridge.isDesktop()) throw redirect({ to: "/inbox" });
  },
  component: FirstStart,
});

function FirstStart() {
  const navigate = useNavigate();
  const { t } = useLingui();

  return (
    <main id="main-content" tabIndex={-1} className="grid min-h-svh content-center px-5 py-12">
      <div className="mx-auto w-full max-w-md">
        <div className="mb-6 flex items-center justify-center gap-3 font-semibold">
          <img src="/favicon.svg" alt="" width="36" height="36" className="rounded-lg" />
          {productName}
        </div>
        <Card className="border ring-0">
          <CardHeader>
            <CardTitle className="font-display text-3xl font-normal">
              <h1>
                <Trans>Connect to your instance</Trans>
              </h1>
            </CardTitle>
            <CardDescription>
              <Trans>
                Enter the address of the Gremlet instance your organization runs. You can change it
                later in Settings.
              </Trans>
            </CardDescription>
          </CardHeader>
          <CardContent>
            <InstanceForm
              submitLabel={t`Continue`}
              onSaved={() => void navigate({ to: "/inbox" })}
            />
          </CardContent>
        </Card>
      </div>
    </main>
  );
}
