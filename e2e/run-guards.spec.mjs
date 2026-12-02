import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

test("smoke/Run guards: the organization's values and a team's narrower ones are saved and read back", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: {
      name: "Shop",
      key: "SHOP",
      repository: { provider: "git", remote_url: "file:///nowhere.git", default_branch: "main" },
    },
  });
  const team = await api("/v1/teams", {
    method: "POST",
    status: 201,
    data: {
      project_id: project.id,
      name: "Core team",
      harness: "codex",
      repo_access: "write",
      lead: { name: "Rivet", role_description: "Core team lead" },
    },
  });

  await signIn(page, platform);
  await page.goto(`${platform.origin}/settings/guards`);
  const organization = page.getByRole("form", { name: "Organization run guards" });
  await expect(organization.locator("[data-guard=attempt_limit]")).toHaveValue("5");
  await organization.locator("[data-guard=attempt_limit]").fill("3");
  await organization.locator("[data-guard=issue_runs_per_hour]").fill("0");
  await organization.getByRole("button", { name: "Save" }).click();
  await expect(organization.getByRole("alert")).toContainText(
    "enter a whole number from 1 to 1000",
  );
  await organization.locator("[data-guard=issue_runs_per_hour]").fill("20");
  await organization.getByRole("button", { name: "Save" }).click();
  await expect(page.locator("[data-guards-saved]")).toBeVisible();
  expect((await api("/v1/organization")).guards).toMatchObject({
    attempt_limit: 3,
    issue_runs_per_hour: 20,
    team_runs_per_hour: 60,
  });

  await page.getByLabel("Give a team values of its own").selectOption(team.id);
  await page.getByRole("button", { name: "Set values" }).click();
  const narrower = page.getByRole("form", { name: "Narrower values for Core team" });
  await narrower.locator("[data-guard=issue_runs_per_hour]").fill("6");
  await narrower.locator("[data-guard=attempt_limit]").fill("9");
  await narrower.getByRole("button", { name: "Save" }).click();
  const row = page.locator(`[data-guard-team="${team.id}"]`);
  await expect(row.locator("[data-guard-chip=issue_runs_per_hour]")).toContainText(": 6");
  await expect(row.locator("[data-guard-chip=attempt_limit]")).toContainText("changes nothing");
  expect((await api(`/v1/teams/${team.id}`)).settings.guards).toEqual({
    issue_runs_per_hour: 6,
    attempt_limit: 9,
  });

  await page.reload();
  await expect(
    page.locator(`[data-guard-team="${team.id}"] [data-guard-chip=issue_runs_per_hour]`),
  ).toContainText(": 6");
  await expect(
    page
      .getByRole("form", { name: "Organization run guards" })
      .locator("[data-guard=issue_runs_per_hour]"),
  ).toHaveValue("20");
});
