import { expect, test } from "./fixtures.mjs";
import { createIssue, signIn } from "./runs.mjs";

test("smoke/US-10.2 sets a model on one issue, refuses one the harness cannot take, and the next issue keeps the team's", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Atlas", key: "ATL" },
  });
  const team = await api("/v1/teams", {
    method: "POST",
    status: 201,
    data: {
      project_id: project.id,
      name: "Development",
      harness: "oh_my_pi",
      lead: { name: "Pip", model: "anthropic/claude-sonnet-5-5", effort: "medium" },
    },
  });
  const first = await createIssue(api, {
    title: "Run on a stronger model",
    project_id: project.id,
    assignee_team_id: team.id,
  });
  const second = await createIssue(api, {
    title: "Runs on the team's model",
    project_id: project.id,
    assignee_team_id: team.id,
  });

  await signIn(page, platform);
  await page.goto(`${platform.origin}/issues?issue=${first.key}`);
  const panel = page.getByRole("main").locator("[data-run-model]");
  await expect(panel).toContainText("anthropic/claude-sonnet-5-5 · medium");
  await expect(panel).toContainText("The team's, until this issue sets one.");

  await panel.getByRole("button", { name: "Change" }).click();
  await panel.getByLabel("Model").fill("gpt-6-luna");
  await panel.getByRole("button", { name: "Save" }).click();
  await expect(panel.getByRole("alert")).toContainText("provider/model");
  await expect.poll(async () => (await api(`/v1/issues/${first.id}`)).model).toBeNull();

  await panel.getByLabel("Model").fill("anthropic/claude-opus-5-5");
  await panel.getByLabel("Effort").fill("high");
  await panel.getByRole("button", { name: "Save" }).click();
  await expect(panel).toContainText("Set on this issue only.");
  await expect
    .poll(async () => (await api(`/v1/issues/${first.id}`)).model)
    .toBe("anthropic/claude-opus-5-5");

  const untouched = await api(`/v1/issues/${second.id}`);
  expect(untouched.model ?? null).toBeNull();
  expect(untouched.effort ?? null).toBeNull();
  await page.goto(`${platform.origin}/issues?issue=${second.key}`);
  await expect(page.getByRole("main").locator("[data-run-model]")).toContainText(
    "anthropic/claude-sonnet-5-5 · medium",
  );
});
