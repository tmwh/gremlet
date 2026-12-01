import { Button } from "@gremlet/ui/components/button";
import { Input } from "@gremlet/ui/components/input";
import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";
import { toast } from "sonner";
import { useCompany } from "../company/queries";
import {
  type NotificationKind,
  notificationKinds,
  pushRules,
  useNotificationRules,
} from "./notifications-api";
import { deviceLabel, type PushState, useThisDevice } from "./push-device";

// The sentence for each state push on this browser can be in, and for each reason it cannot
// work here.
function StateSentence({ state, host }: { state: PushState; host: string }) {
  const { i18n } = useLingui();
  switch (state.state) {
    case "checking":
      return <Trans>Checking this browser…</Trans>;
    case "off":
      return <Trans>Off. What needs you waits in the inbox.</Trans>;
    case "asking":
      return <Trans>Answer the browser's question.</Trans>;
    case "on": {
      const since = i18n.date(new Date(state.since), { day: "numeric", month: "short" });
      return state.device ? (
        <Trans>
          On since {since}. This device is "{state.device}".
        </Trans>
      ) : (
        <Trans>On since {since}.</Trans>
      );
    }
    case "failed":
      return state.reason ? (
        <Trans>Push could not be turned on: {state.reason}</Trans>
      ) : (
        <Trans>Push could not be turned on: the browser's push service did not answer.</Trans>
      );
    case "ended":
      return (
        <Trans>
          Push stopped on this device: the browser ended its subscription. Turn it on again.
        </Trans>
      );
    case "insecure":
      return (
        <Trans>
          Push needs a secure address. This page was opened over http, and browsers offer push only
          over https: open {host} over https to turn it on.
        </Trans>
      );
    case "blocked":
      return (
        <Trans>
          The browser blocks notifications for {host}. Allow them in the browser's settings for this
          site, then turn push on here.
        </Trans>
      );
    case "unsupported":
      return <Trans>This browser cannot receive push.</Trans>;
    case "iphone":
      return (
        <Trans>
          On an iPhone, add Gremlet to the Home Screen first: Share, then Add to Home Screen. Open
          it from there and turn push on.
        </Trans>
      );
  }
}

// The line above the inbox's lists while this browser gets no push and the person has not
// said not now. The browser's question comes only after the press.
export function PushOffer() {
  const { t } = useLingui();
  const company = useCompany();
  const device = useThisDevice();
  const key = `gremlet.push-offer.${JSON.stringify(company.scope)}`;
  const [dismissed, setDismissed] = useState(() => localStorage.getItem(key) === "dismissed");
  const { state } = device.state;
  if (dismissed || !["off", "asking", "failed", "iphone"].includes(state)) return null;
  return (
    <section
      aria-label={t`Push on this device`}
      data-push-offer={state}
      className="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-xl border bg-card px-4 py-3 text-sm"
    >
      <p className="min-w-0 flex-1">
        {state === "off" ? (
          <Trans>Get what needs you on this device.</Trans>
        ) : (
          <StateSentence state={device.state} host={window.location.host} />
        )}
      </p>
      {(state === "off" || state === "failed") && (
        <Button size="sm" onClick={() => void device.turnOn(deviceLabel(navigator.userAgent))}>
          {state === "failed" ? <Trans>Try again</Trans> : <Trans>Turn on push</Trans>}
        </Button>
      )}
      <Button
        variant="ghost"
        size="sm"
        onClick={() => {
          localStorage.setItem(key, "dismissed");
          setDismissed(true);
        }}
      >
        <Trans>Not now</Trans>
      </Button>
    </section>
  );
}

const blockClass = "space-y-3 rounded-xl border bg-card p-4 sm:p-5";

export function NotificationSettings() {
  return (
    <div className="max-w-3xl space-y-5">
      <ThisDevice />
      <YourDevices />
      <WhatIsPushed />
      <p className="text-sm text-muted-foreground">
        <Trans>E-mail comes later.</Trans>
      </p>
    </div>
  );
}

function ThisDevice() {
  const { t } = useLingui();
  const device = useThisDevice();
  const [label, setLabel] = useState(() => deviceLabel(navigator.userAgent));
  const { state } = device.state;
  return (
    <section aria-labelledby="push-this-device" data-push-state={state} className={blockClass}>
      <h2 id="push-this-device" className="font-semibold">
        <Trans>Push on this device</Trans>
      </h2>
      <p role={state === "failed" ? "alert" : "status"} className="text-sm">
        <StateSentence state={device.state} host={window.location.host} />
      </p>
      {(state === "off" || state === "ended" || state === "failed") && (
        <form
          className="flex flex-wrap items-end gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            void device.turnOn(label);
          }}
        >
          <div className="grid min-w-0 flex-1 gap-1 text-sm">
            <label htmlFor="push-device-name" className="text-muted-foreground">
              <Trans>Name of this device</Trans>
            </label>
            <Input
              id="push-device-name"
              value={label}
              maxLength={100}
              onChange={(event) => setLabel(event.target.value)}
            />
          </div>
          <Button type="submit">{state === "failed" ? t`Try again` : t`Turn on`}</Button>
        </form>
      )}
      {state === "on" && (
        <Button variant="outline" onClick={() => void device.turnOff().catch(() => device.reset())}>
          <Trans>Turn off</Trans>
        </Button>
      )}
    </section>
  );
}

function YourDevices() {
  const { t, i18n } = useLingui();
  const device = useThisDevice();
  const items = device.subscriptions.data;
  const day = (value: string) => i18n.date(new Date(value), { day: "numeric", month: "short" });
  const time = (value: string) => i18n.date(new Date(value), { timeStyle: "short" });
  async function remove(id: string, name: string) {
    try {
      await device.remove(id);
      toast(t`Removed. ${name} stops getting pushes.`);
    } catch {
      toast.error(t`Could not remove ${name}. Try again.`);
    }
  }
  return (
    <section aria-labelledby="push-devices" className={blockClass}>
      <h2 id="push-devices" className="font-semibold">
        <Trans>Your devices</Trans>
      </h2>
      {device.subscriptions.isPending ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading your devices…</Trans>
        </p>
      ) : device.subscriptions.isError ? (
        <p role="alert" className="text-sm text-muted-foreground">
          <Trans>Could not load your devices.</Trans>
        </p>
      ) : !items?.length ? (
        <p className="text-sm text-muted-foreground">
          <Trans>No device gets pushes yet.</Trans>
        </p>
      ) : (
        <ul aria-label={t`Your devices`} className="divide-y">
          {items.map((item) => {
            const name = item.device ?? t`A device`;
            return (
              <li
                key={item.id}
                data-device={item.id}
                className="flex flex-wrap items-start gap-3 py-3"
              >
                <div className="min-w-0 flex-1 space-y-0.5 text-sm">
                  <p className="font-medium wrap-anywhere">
                    {name}
                    {item.id === device.thisId && (
                      <span className="ml-2 text-xs font-normal text-muted-foreground">
                        <Trans>This device</Trans>
                      </span>
                    )}
                  </p>
                  <p className="text-muted-foreground">
                    <Trans>Added {day(item.created_at)}</Trans>
                    {" · "}
                    {item.last_success_at ? (
                      <Trans>Last push reached it at {time(item.last_success_at)}</Trans>
                    ) : (
                      <Trans>No push has reached it yet</Trans>
                    )}
                  </p>
                  {item.failed_count > 0 && (
                    <p className="text-muted-foreground">
                      <Trans>
                        {item.failed_count} pushes in a row did not reach it. Gremlet waits longer
                        before each try, and removes the device if its push service says it is gone.
                      </Trans>
                    </p>
                  )}
                </div>
                <Button variant="outline" size="sm" onClick={() => void remove(item.id, name)}>
                  <Trans>Remove</Trans>
                </Button>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

function WhatIsPushed() {
  const { t, i18n } = useLingui();
  const { query, update } = useNotificationRules();
  const [error, setError] = useState(false);
  const rules = query.data;
  async function save(kinds: NotificationKind[] | null) {
    setError(false);
    try {
      await update.mutateAsync(kinds && notificationKinds.filter((kind) => kinds.includes(kind)));
    } catch {
      setError(true);
    }
  }
  return (
    <section aria-labelledby="push-rules" className={blockClass}>
      <h2 id="push-rules" className="font-semibold">
        <Trans>What is pushed</Trans>
      </h2>
      <p className="text-sm text-muted-foreground">
        <Trans>
          Everything is in your inbox either way. These choose what also reaches your devices.
        </Trans>
      </p>
      {query.isPending ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading your push rules…</Trans>
        </p>
      ) : !rules ? (
        <p role="alert" className="text-sm text-muted-foreground">
          <Trans>Could not load your push rules.</Trans>
        </p>
      ) : (
        <>
          {pushRules.map((group) => (
            <fieldset key={group.label.id} className="space-y-1">
              <legend className="pb-1 text-xs font-medium tracking-wide text-muted-foreground uppercase">
                {i18n._(group.label)}
              </legend>
              {group.kinds.map(([kind, label]) => {
                const on = rules.push_kinds.includes(kind);
                return (
                  <label
                    key={kind}
                    className="flex min-h-10 items-center justify-between gap-3 text-sm"
                  >
                    <span className="min-w-0">{i18n._(label)}</span>
                    <input
                      type="checkbox"
                      role="switch"
                      aria-checked={on}
                      data-kind={kind}
                      checked={on}
                      disabled={update.isPending}
                      onChange={() =>
                        void save(
                          on
                            ? rules.push_kinds.filter((pushed) => pushed !== kind)
                            : [...rules.push_kinds, kind],
                        )
                      }
                      className="h-5 w-9 shrink-0 cursor-pointer appearance-none rounded-full bg-muted shadow-inner transition-colors before:block before:size-4 before:translate-x-0.5 before:translate-y-0.5 before:rounded-full before:bg-background before:shadow before:transition-transform checked:bg-primary checked:before:translate-x-4.5 focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none disabled:opacity-60"
                    />
                  </label>
                );
              })}
            </fieldset>
          ))}
          {error && (
            <p role="alert" className="text-sm text-destructive">
              <Trans>Could not save that change; the switch is back as it was. Try again.</Trans>
            </p>
          )}
          {!rules.default && (
            <p className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
              <Trans>You changed these.</Trans>
              <Button
                variant="outline"
                size="sm"
                disabled={update.isPending}
                onClick={() => void save(null)}
              >
                <Trans>Back to the defaults</Trans>
              </Button>
            </p>
          )}
        </>
      )}
      <div className="space-y-2 border-t pt-3">
        <h3 className="text-sm font-medium">
          <Trans>What a push shows</Trans>
        </h3>
        <div
          aria-hidden
          className="max-w-sm rounded-lg border bg-background px-3 py-2 text-sm shadow-sm"
        >
          <p className="font-medium">{t`Answer: Which cache should the service use?`}</p>
          <p className="text-muted-foreground">SHOP-12</p>
        </div>
        <p className="text-sm text-muted-foreground">
          <Trans>
            A push shows the title and the issue. The text of a question, an error or a comment
            stays on your instance until you open it.
          </Trans>
        </p>
      </div>
    </section>
  );
}
