import { expect, test } from "./fixtures.mjs";
import { createIssue, signIn } from "./runs.mjs";

test("smoke/issue deliverables are listed, asked for changes on, then approved", async ({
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
