import { misfits } from "./fit-check.mjs";
import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

test("smoke/US-21.3 on a 390 px phone the issue filters are chips for projects and teams, and pick members, labels and parents by name", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const create = (path, data) => api(path, { method: "POST", status: 201, data });
  const atlas = await create("/v1/projects", { name: "Atlas", key: "ATL" });
  const editorial = await create("/v1/projects", { name: "Editorial", key: "EDIT" });
  const core = await create("/v1/teams", {
    project_id: atlas.id,
    name: "Core team",
    harness: "oh_my_pi",
    lead: { name: "Morgan" },
  });
  const parent = await create("/v1/issues", { project_id: atlas.id, title: "Launch the site" });
  const child = await create("/v1/issues", {
    project_id: atlas.id,
    title: "Write the launch notes",
    assignee_team_id: core.id,
    labels: ["docs"],
    parent_issue: parent.key,
  });
  const other = await create("/v1/issues", {
    project_id: editorial.id,
    title: "Edit the style guide",
  });

  await page.setViewportSize({ width: 390, height: 844 });
  await signIn(page, platform);
  const main = page.getByRole("main");
  const shows = (issue) => main.getByRole("link", { name: issue.title, exact: true });
  const chip = (group, name) =>
    main
      .getByRole("radiogroup", { name: group, exact: true })
      .getByRole("radio", { name, exact: true });
  const tap = (group, name) =>
    main
      .getByRole("radiogroup", { name: group, exact: true })
      .getByText(name, { exact: true })
      .click();
  await expect(shows(other)).toBeVisible();
  expect(await page.evaluate(misfits)).toEqual([]);

  await tap("Project", "Atlas");
  await expect(shows(other)).toHaveCount(0);
  await expect(shows(parent)).toBeVisible();
  for (const name of ["All teams", "Core team"]) {
    const box = await main
      .getByRole("radiogroup", { name: "Team", exact: true })
      .getByText(name, { exact: true })
      .boundingBox();
    expect(box?.height).toBeGreaterThanOrEqual(44);
  }
  await tap("Team", "Core team");
  await expect(shows(parent)).toHaveCount(0);
  await expect(shows(child)).toBeVisible();
  await tap("Team", "All teams");

  await main.getByText("Advanced filters", { exact: true }).click();
  await expect(main.getByLabel("Assigned member", { exact: true }).locator("option")).toContainText(
    ["Any member", "Current member (me)"],
  );
  const label = main.getByLabel("Label", { exact: true });
  await expect(label.locator("option", { hasText: "docs" })).toHaveCount(1);
  await label.selectOption({ label: "docs" });
  await main.getByRole("button", { name: "Apply filters", exact: true }).click();
  await expect(shows(parent)).toHaveCount(0);
  await expect(shows(child)).toBeVisible();
  expect(await page.evaluate(misfits)).toEqual([]);

  await main.getByRole("button", { name: "Clear filters", exact: true }).click();
  await expect(chip("Project", "All projects")).toBeChecked();
  await expect(shows(other)).toBeVisible();
});
