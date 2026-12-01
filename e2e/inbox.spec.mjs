import { expect, test } from "./fixtures.mjs";
import { createIssue, runs, signIn, startRunWorker } from "./runs.mjs";

const gremlet = (name, input) => ({ do: "tool", server: "gremlet", name, input });
const question = (prompt) =>
  gremlet("ask_question", {
    prompt,
    options: [
      { label: "Redis", effect: "Adds a Redis service to the deploy" },
      { label: "In memory", effect: "Keeps the cache inside the process" },
    ],
  });

test("smoke/US-21.1 the inbox lists live every ask and approval the member may act on, and each opens its card", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(180_000);
  test.fail(
    true,
    "Waits for two platform fixes: an open card moves with the responsibility, and a run that ends on an open ask raises no second card, so the badge counts each decision once.",
  );
  const api = await platform.setup();
  const organization = await api("/v1/organization");
  const member = await platform.addMember(organization.id);
  const { team } = await startRunWorker({ platform, api, stub, scratch }, [
    {
      when: "Pick the cache",
      steps: [
        question("Which cache should the service use?"),
        gremlet("ask_approval", {
          summary: "Post the cache plan on the issue",
          tool: "comment_add",
          input: { issue: "SHOP-1", body: "cache-plan-mark" },
        }),
        { do: "say", text: "asked" },
      ],
    },
    { when: "Someone else's", steps: [question("Which cache for the other service?")] },
    { when: "Later question", steps: [question("Which cache for the late service?")] },
  ]);
  const ended = async (issue) =>
    expect.poll(async () => (await runs(api, issue))[0]?.state, { timeout: 30_000 }).toBe("ended");
  const mine = await createIssue(api, { title: "Pick the cache", assignee_team_id: team.id });
  const theirs = await createIssue(api, {
    title: "Someone else's cache",
    assignee_team_id: team.id,
  });
  await ended(mine);
  await ended(theirs);
  await api(`/v1/issues/${theirs.id}/update`, {
    method: "POST",
    data: { responsible_member_id: member.memberId },
  });

  await signIn(page, platform);
  const nav = page.getByRole("navigation", { name: "Workspace navigation" });
  const count = nav.getByRole("link", { name: /^Inbox/ }).locator("[data-needs-count]");
  await expect(count).toHaveAttribute("data-needs-count", "2");
  await expect(nav.getByRole("link", { name: /^Inbox/ })).toHaveAccessibleName(
    /^Inbox\s*2 need you$/,
  );

  await page.goto(`${platform.origin}/inbox`);
  const list = page.getByRole("list", { name: "Needs you" });
  const cards = list.locator("[data-request]");
  await expect(cards).toHaveCount(2);
  await expect(list).not.toContainText("Which cache for the other service?");
  await expect(list.locator('[data-request="approval"]')).toContainText("SHOP-1");
  await expect(list.locator('[data-request="question"]')).toContainText("SHOP-1");
  await expect(list.locator('[data-request="question"]')).toContainText(
    "Adds a Redis service to the deploy",
  );

  const late = await createIssue(api, { title: "Later question", assignee_team_id: team.id });
  await expect(cards).toHaveCount(3, { timeout: 30_000 });
  await expect(count).toHaveAttribute("data-needs-count", "3");
  const lateCard = list.locator("[data-request]", { hasText: "Which cache for the late service?" });
  await expect(lateCard).toContainText(late.key);
  await lateCard.getByRole("button", { name: /In memory/ }).click();
  await expect(cards).toHaveCount(2);
  await expect(count).toHaveAttribute("data-needs-count", "2");
  const [answered] = (await api(`/v1/asks?issue=${late.id}`)).items;
  expect(answered.answer).toMatchObject({ choice: "In memory" });

  const approval = list.locator('[data-request="approval"]');
  const approvalId = await approval.getAttribute("id");
  await approval.getByRole("link", { name: /SHOP-1/ }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues?issue=SHOP-1#${approvalId}`);
  await expect(page.locator(`#${approvalId}`)).toBeFocused();

  await page.setViewportSize({ width: 390, height: 800 });
  await page.goto(`${platform.origin}/inbox`);
  const bar = page.getByRole("navigation", { name: "Sections" });
  await expect(bar.locator("[data-needs-count]")).toHaveAttribute("data-needs-count", "2");
  await list.locator('[data-request="approval"]').getByRole("button", { name: "Approve" }).click();
  await expect(cards).toHaveCount(1);
  await expect(bar.locator("[data-needs-count]")).toHaveAttribute("data-needs-count", "1");
  await expect
    .poll(async () => (await api(`/v1/issues/${mine.id}/comments`)).items.map((c) => c.body))
    .toContain("cache-plan-mark");
});
