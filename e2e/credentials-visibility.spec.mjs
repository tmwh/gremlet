import { expect, test } from "./fixtures.mjs";
import { createIssue, runs, signIn, startRunWorker } from "./runs.mjs";

test("smoke/Usage credentials: a member who is not an owner or admin is handed no one else's logins, keys or credential costs", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(180_000);
  const api = await platform.setup();
  const { team } = await startRunWorker({ platform, api, stub, scratch }, [
    { when: "Pay for it", steps: [{ do: "say", text: "paid" }] },
  ]);
  const issue = await createIssue(api, { title: "Pay for it", assignee_team_id: team.id });
  await expect
    .poll(async () => (await runs(api, issue))[0]?.state, { timeout: 30_000 })
    .toBe("ended");

  const organization = await api("/v1/organization");
  const ownerLogins = (await api("/v1/workers/logins")).items;
  const ownerUsage = (await api("/v1/usage?group_by=account")).items;
  const ownerKeys = (await api("/v1/organization/keys")).items;
  expect(ownerLogins.length).toBeGreaterThan(0);
  expect(ownerUsage.some((row) => row.key?.startsWith("okey_"))).toBe(true);
  expect(ownerKeys).toHaveLength(1);

  const member = await platform.addMember(organization.id);
  await signIn(page, platform, member);
  const asMember = (path) =>
    page.evaluate(
      async ([target, org]) => {
        const response = await fetch(target, { headers: { "Gremlet-Organization": org } });
        return { status: response.status, body: await response.json().catch(() => null) };
      },
      [path, organization.id],
    );
  const logins = await asMember("/v1/workers/logins");
  expect(logins.status).toBe(200);
  expect(logins.body.items).toEqual([]);
  expect(logins.body.organization_keys).toBeNull();
  const usage = await asMember("/v1/usage?group_by=account");
  expect(usage.status).toBe(200);
  expect(usage.body.items.map((row) => row.key)).toEqual([null]);
  const tokens = (rows) =>
    rows.reduce(
      (sum, row) => sum + row.input_tokens + row.cached_input_tokens + row.output_tokens,
      0,
    );
  expect(tokens(usage.body.items)).toBe(tokens(ownerUsage));
  const keys = await asMember("/v1/organization/keys");
  expect(keys.status).toBe(403);
  expect(JSON.stringify(keys.body)).not.toContain("okey_");
});
