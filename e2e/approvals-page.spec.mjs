import { expect, test } from "./fixtures.mjs";
import { createIssue, runs, signIn, startRunWorker } from "./runs.mjs";

const gremlet = (name, input) => ({ do: "tool", server: "gremlet", name, input });
const approval = (issue, summary, body) =>
  gremlet("ask_approval", {
    summary,
    tool: "comment_add",
    input: { issue, body },
  });

test("smoke/Approvals: pending approvals are decided from Settings and move to the decided list", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(180_000);
  const api = await platform.setup();
  const { team } = await startRunWorker({ platform, api, stub, scratch }, [
    {
      when: "Post the plan",
      steps: [
        approval("SHOP-1", "Post the plan on the issue", "plan-mark"),
        { do: "say", text: "asked" },
      ],
    },
    {
      when: "Post the notes",
      steps: [
        approval("SHOP-2", "Post the notes on the issue", "notes-mark"),
        { do: "say", text: "asked" },
      ],
    },
  ]);
  const plan = await createIssue(api, { title: "Post the plan", assignee_team_id: team.id });
  const notes = await createIssue(api, { title: "Post the notes", assignee_team_id: team.id });
  for (const issue of [plan, notes])
    await expect
      .poll(async () => (await runs(api, issue))[0]?.state, { timeout: 30_000 })
      .toBe("ended");

  await signIn(page, platform);
  await page.goto(`${platform.origin}/settings/approvals`);
  const waiting = page.getByRole("region", { name: "Waiting for a decision" });
  await expect(waiting.locator('[data-request="approval"]')).toHaveCount(2);
  await expect(page.getByText("Nothing has been decided yet.")).toBeVisible();

  const planCard = waiting.locator('[data-request="approval"]', { hasText: "Post the plan" });
  await planCard.getByRole("button", { name: "Approve" }).click();
  await expect(planCard).toHaveCount(0);
  const notesCard = waiting.locator('[data-request="approval"]', { hasText: "Post the notes" });
  await notesCard.getByPlaceholder("Add a note for the team (optional)").fill("Not today");
  await notesCard.getByRole("button", { name: "Deny" }).click();

  await expect(waiting.locator('[data-request="approval"]')).toHaveCount(0);
  await expect(page.locator("[data-approvals-none]")).toBeVisible();
  const decided = page.getByRole("region", { name: "Decided" });
  const rows = decided.locator("[data-approval]");
  await expect(rows).toHaveCount(2);
  await expect(decided.locator("[data-approval-state=rejected]")).toContainText("Not today");
  await expect(decided.locator("[data-approval-state=rejected]")).toContainText("You decided on");
  await expect(decided.locator("[data-approval-state=rejected]")).toContainText(notes.key);
  await expect(decided.locator("[data-approval-state=executed]")).toContainText(plan.key);
  await expect
    .poll(async () => (await api(`/v1/issues/${plan.id}/comments`)).items.map((c) => c.body))
    .toContain("plan-mark");
});
