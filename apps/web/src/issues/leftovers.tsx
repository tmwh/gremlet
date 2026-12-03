import { Card, CardContent } from "@gremlet/ui/components/card";
import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useCompany } from "../company/queries";

// RUN-17: the issues a returning worker left work on, before anyone opens them.
export function useLeftovers() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("leftovers"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, response } = await client.GET("/v1/leftovers", {
        params: { header },
        signal,
      });
      if (!response.ok || !data) throw new Error("Could not read the leftovers.");
      return data.items;
    },
  });
}

export function LeftoversCard() {
  const { t } = useLingui();
  const leftovers = useLeftovers();
  const items = leftovers.data ?? [];
  if (items.length === 0) return null;
  return (
    <Card className="mb-4 py-3" data-leftovers>
      <CardContent className="grid gap-1.5 text-sm">
        <p className="font-medium">
          <Trans>A returning worker left work behind</Trans>
        </p>
        <p className="text-sm text-muted-foreground">
          <Trans>Open the issue to start its next run from that work, or to discard it.</Trans>
        </p>
        <ul className="grid gap-1" aria-label={t`Issues with a leftover`}>
          {items.map((item) => (
            <li key={item.issue_id} data-leftover-issue={item.key}>
              <Link
                to="/issues"
                search={{ issue: item.key }}
                className="font-mono underline underline-offset-2"
              >
                {item.key}
              </Link>{" "}
              <span className="text-muted-foreground">
                {item.title} · {item.count === 1 ? t`one leftover` : t`${item.count} leftovers`}
              </span>
            </li>
          ))}
        </ul>
      </CardContent>
    </Card>
  );
}
