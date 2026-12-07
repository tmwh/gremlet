import { expect, test } from "./fixtures.mjs";
import { createIssue, signIn } from "./runs.mjs";

test("smoke/issue-deliverables are listed, asked for changes on, then approved", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const issue = await createIssue(api, { title: "Write the plan" });
  const submit = (title, url) =>
    api(`/v1/issues/${issue.id}/deliverables`, {
      method: "POST",
      status: 201,
      data: { kind: "link", title, url, note: "For review" },
    });
  await submit("The plan", "https://example.com/plan");
  await submit("Release notes", "https://example.com/notes");

  await signIn(page, platform);
  await page.goto(platform.origin + "/issues?issue=" + issue.key);
  const tab = page.getByRole("tab", { name: /^Deliverables/ });
  await expect(tab).toContainText("2");
  await tab.click();

  const plan = page.locator("[data-deliverable]", { hasText: "The plan" });
  await expect(plan.getByRole("link", { name: "https://example.com/plan" })).toHaveAttribute(
    "href",
    "https://example.com/plan",
  );
  await expect(plan.getByRole("button", { name: "Request changes" })).toBeDisabled();
  await plan.getByRole("textbox").fill("Add the rollout steps");
  await plan.getByRole("button", { name: "Request changes" }).click();
  await expect(plan).toHaveAttribute("data-deliverable-state", "changes_requested");
  await expect(plan.locator("[data-latest-review]")).toContainText("Add the rollout steps");

  const notes = page.locator("[data-deliverable]", { hasText: "Release notes" });
  await notes.getByRole("button", { name: "Approve" }).click();
  await expect(notes).toHaveAttribute("data-deliverable-state", "approved");
  await expect(tab).not.toContainText(/\d/);
});

test("smoke/external-action a record of an external action states what was done, where, and when, and is reviewed", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const issue = await createIssue(api, { title: "Publish the release" });
  const at = "2026-12-06T13:02:00Z";
  const record = await api(`/v1/issues/${issue.id}/deliverables`, {
    method: "POST",
    status: 201,
    data: {
      kind: "external_action",
      title: "Posted the release announcement",
      note: "In the community channel, once the deploy was green.",
      url: "https://community.example.com/posts/7",
      action_at: at,
    },
  });
  expect(record.action_at).toBe(at);

  await signIn(page, platform);
  await page.goto(platform.origin + "/issues?issue=" + issue.key);
  await page.getByRole("tab", { name: /^Deliverables/ }).click();
  const card = page.locator(`[data-deliverable="${record.id}"]`);
  await expect(card).toContainText("External action");
  await expect(card).toContainText("Posted the release announcement");
  await expect(card).toContainText("In the community channel");
  await expect(card.locator("[data-action-at] time")).toHaveAttribute("datetime", at);
  await expect(
    card.getByRole("link", { name: "https://community.example.com/posts/7" }),
  ).toHaveAttribute("href", "https://community.example.com/posts/7");
  await card.getByRole("button", { name: "Approve" }).click();
  await expect(card).toHaveAttribute("data-deliverable-state", "approved");
});
