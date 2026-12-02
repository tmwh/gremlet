import { expect, test } from "./fixtures.mjs";
import { createIssue, signIn, startRunWorker } from "./runs.mjs";

const script = [
  {
    when: "Fill the context",
    steps: [
      { do: "say", text: "before-compaction-mark" },
      { do: "compact" },
      { do: "say", text: "after-compaction-mark" },
    ],
  },
];

test("smoke/compaction shows where the harness compacted the conversation", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(120_000);
  const api = await platform.setup();
  const { team } = await startRunWorker({ platform, api, stub, scratch }, script);
  const issue = await createIssue(api, { title: "Fill the context", assignee_team_id: team.id });
  await signIn(page, platform);
  await page.goto(platform.origin + "/issues?issue=" + issue.key);
  const log = page.getByRole("log", { name: "Conversation" });
  await expect(log.getByText("after-compaction-mark", { exact: true })).toBeVisible({
    timeout: 60_000,
  });
  const line = log.locator("[data-compaction]");
  await expect(line).toHaveCount(1);
  await expect(line).toContainText(/The conversation was compacted/);
  const before = await log.getByText("before-compaction-mark", { exact: true }).boundingBox();
  const at = await line.boundingBox();
  const after = await log.getByText("after-compaction-mark", { exact: true }).boundingBox();
  expect(before.y).toBeLessThan(at.y);
  expect(at.y).toBeLessThan(after.y);
  await expect(log.locator("[data-run-compactions]")).toHaveText("1 compaction");
});
