import { writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { expect, test } from "./fixtures.mjs";
import { createIssue, pairWorker, runs, signIn } from "./runs.mjs";

// A script whose lead holds the workspace, so the run is still running when its worker goes away.
const holding = [
  {
    when: "Hold the workspace",
    steps: [
      { do: "tool", name: "shell", input: { command: "sleep 120" } },
      { do: "say", text: "held" },
    ],
  },
];

const SAID = "The run's worker has been away longer than its pool's grace period.";

test("smoke/run recovery: a run whose worker is gone is its own card on the issue list and the inbox, and ending it takes the card away", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(300_000);
  const api = await platform.setup();
  // A pool with no grace period: a run counts as stranded as soon as its worker's link is offline.
  await api("/v1/worker-pools", {
    method: "POST",
    data: { name: "eager", replaceable: true, grace_seconds: 0 },
  });
  await api("/v1/organization/keys", {
    method: "POST",
    data: { harness: "codex", api_key: "e2e-not-a-real-key" },
  });
  const script = resolve(scratch, "runner-script.json");
  await writeFile(script, JSON.stringify({ lead: holding, subagents: [] }));
  const workerId = await pairWorker(platform, api, "runner", { pool: "eager" });
  const running = platform
    .worker("runner")
    .run("--stub-harness", stub.program, "--stub-script", script);
  await expect
    .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === workerId)?.status, {
      timeout: 30_000,
    })
    .toBe("online");

  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Shop", key: "SHOP" },
  });
  const team = await api("/v1/teams", {
    method: "POST",
    status: 201,
    data: {
      project_id: project.id,
      name: "Core team",
      harness: "codex",
      lead: { name: "Rivet", role_description: "Core team lead" },
    },
  });
  const issue = await createIssue(api, {
    title: "Hold the workspace",
    project_id: project.id,
    assignee_team_id: team.id,
  });
  await expect
    .poll(async () => (await runs(api, issue))[0]?.state, { timeout: 90_000 })
    .toBe("running");

  // The worker goes away mid-run: its link drops, and the next sweep of the platform marks the run.
  await running.stop();
  await expect
    .poll(async () => (await runs(api, issue))[0]?.needs_recovery_since, { timeout: 150_000 })
    .not.toBeNull();

  await signIn(page, platform);
  await page.goto(`${platform.origin}/issues`);
  const list = page.locator("[data-recovery-card]");
  await expect(list).toBeVisible();
  await expect(list).toContainText("A run needs recovery");
  await expect(list).toContainText("Its worker never came back");
  const row = list.locator(`[data-recovery="${issue.key}"]`);
  await expect(row).toContainText(issue.key);
  await expect(row.locator("[data-recovery-said]")).toContainText(SAID);
  await expect(row.getByRole("link", { name: issue.key })).toHaveAttribute(
    "href",
    new RegExp(`issue=${issue.key}`),
  );

  await page.goto(`${platform.origin}/inbox`);
  const inbox = page.locator("[data-recovery-card]");
  await expect(inbox).toBeVisible();
  await expect(inbox.locator(`[data-recovery="${issue.key}"]`)).toContainText(issue.key);
  await inbox.getByRole("button", { name: "End the run now" }).click();
  await expect(page.locator("[data-recovery-card]")).toHaveCount(0);

  await expect
    .poll(async () => (await runs(api, issue))[0], { timeout: 30_000 })
    .toMatchObject({ needs_recovery_since: null, state: "ended" });

  await page.goto(`${platform.origin}/issues`);
  await expect(page.locator("[data-recovery-card]")).toHaveCount(0);
});
