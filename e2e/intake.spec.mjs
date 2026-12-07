import { admin, expect, test } from "./fixtures.mjs";

async function signIn(page, platform) {
  await page.goto(`${platform.origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill(admin.password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues`);
}

test("smoke/intake-routing sets a project's intake team and ordered routing rules, and an issue says how it was assigned", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Atlas", key: "ATL" },
  });
  const team = (name, lead) =>
    api("/v1/teams", {
      method: "POST",
      status: 201,
      data: {
        project_id: project.id,
        name,
        harness: "oh_my_pi",
        lead: { name: lead, role_description: "Leads the team." },
      },
    });
  const management = await team("Management", "Gaffer");
  const qa = await team("QA", "Quill");
  const docs = await team("Docs", "Ink");
  await signIn(page, platform);
  await page.goto(`${platform.origin}/projects/${project.id}`);
  const main = page.getByRole("main");
  await main.getByRole("tab", { name: "Settings", exact: true }).click();
  const intake = main.locator("[data-intake]");
  await expect(intake.locator("[data-intake-summary]")).toContainText(
    "Issues nobody assigns wait unassigned.",
  );

  await intake.getByLabel("Intake team").selectOption({ label: "Management" });
  await expect(intake.locator("[data-intake-summary]")).toContainText(
    "No rules: everything nobody assigns goes to Management.",
  );
  for (const [labels, to] of [
    ["docs", "Docs"],
    ["bug, crash", "QA"],
  ]) {
    await intake.getByRole("button", { name: "Add a rule", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Add a routing rule" });
    await dialog.getByLabel("Has a label").fill(labels);
    await dialog.getByLabel("Goes to").selectOption({ label: to });
    await dialog.getByRole("button", { name: "Add the rule", exact: true }).click();
    await expect(dialog).toBeHidden();
  }
  await intake.getByRole("button", { name: "Move rule 2 up", exact: true }).click();
  const rules = intake.getByRole("list", { name: "Routing rules" });
  await expect(rules.locator('[data-rule="1"]')).toContainText("Labels bug or crash → QA");
  await expect(rules.locator('[data-rule="2"]')).toContainText("Label docs → Docs");
  await expect(intake.locator("[data-intake-summary]")).toContainText(
    "The first rule that matches wins, and what no rule matches goes to Management.",
  );
  await expect
    .poll(async () => api(`/v1/projects/${project.id}/intake`))
    .toEqual({
      project_id: project.id,
      intake_team_id: management.id,
      rules: [
        { labels: ["bug", "crash"], team_id: qa.id },
        { labels: ["docs"], team_id: docs.id },
      ],
    });

  const crash = await api("/v1/issues", {
    method: "POST",
    status: 201,
    data: { title: "It crashes on start", project_id: project.id, labels: ["crash", "docs"] },
  });
  expect(crash).toMatchObject({ assignee_team_id: qa.id, assigned_by: { how: "rule" } });
  await page.goto(`${platform.origin}/issues?issue=${crash.key}`);
  await expect(main.locator("[data-assigned-by]")).toHaveText("By rule 1, label bug or crash");
  await expect(main.getByText("Assigned to QA by rule 1, label bug or crash")).toBeVisible();

  const question = await api("/v1/issues", {
    method: "POST",
    status: 201,
    data: { title: "Which release is next", project_id: project.id },
  });
  expect(question).toMatchObject({ assignee_team_id: management.id });
  await page.goto(`${platform.origin}/issues?issue=${question.key}`);
  await expect(main.locator("[data-assigned-by]")).toHaveText("The intake team: no rule matched");
  await expect(
    main.getByText("Assigned to Management, the intake team: no rule matched"),
  ).toBeVisible();

  await page.goto(`${platform.origin}/projects/${project.id}`);
  await main.getByRole("tab", { name: "Settings", exact: true }).click();
  await intake.getByLabel("Intake team").selectOption({ label: "No intake team" });
  await expect(intake.locator("[data-intake-summary]")).toContainText(
    "The first rule that matches wins. What no rule matches waits unassigned.",
  );
  const stray = await api("/v1/issues", {
    method: "POST",
    status: 201,
    data: { title: "Tidy the readme", project_id: project.id, labels: ["chore"] },
  });
  expect(stray.assignee_team_id ?? null).toBeNull();
  await page.goto(`${platform.origin}/issues?issue=${stray.key}`);
  await expect(main.locator("[data-unrouted]")).toBeVisible();
});
