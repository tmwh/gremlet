import { admin, expect, test } from "./fixtures.mjs";

const repository = { provider: "git", remote_url: "https://git.example.test/acme/atlas.git" };

async function signIn(page, platform) {
  await page.goto(`${platform.origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill(admin.password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues`);
}

test("smoke/US-09.1 hires the built-in management template from its preview, which creates both teams with their reporting line", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Atlas", key: "ATL", repository },
  });
  await signIn(page, platform);
  await page.goto(`${platform.origin}/projects/${project.id}`);
  const main = page.getByRole("main");
  await main.getByRole("button", { name: "Hire a team", exact: true }).click();
  const hire = page.getByRole("dialog", { name: "Hire into Atlas", exact: true });
  await expect(hire.getByRole("radio", { name: /^Blank team/ })).toBeChecked();
  await hire.getByRole("radio", { name: /^Management over development/ }).check();
  await hire.getByRole("button", { name: "Continue", exact: true }).click();
  await hire.getByRole("button", { name: "Review", exact: true }).click();

  const management = hire.locator('[data-preview-team="Management"]');
  const development = hire.locator('[data-preview-team="Development"]');
  await expect(hire.getByRole("heading", { name: "Everything this creates" })).toBeVisible();
  await expect(management).toContainText("Claude Code");
  await expect(management).toContainText("in Atlas");
  await expect(management.locator("[data-preview-terms]")).toContainText("may: staffing");
  await expect(management.locator('[data-agent="Gaffer"]')).toContainText("haiku");
  await expect(development).toContainText("oh-my-pi");
  await expect(development.locator("[data-preview-terms]")).toContainText(
    "1 at the start · up to 3",
  );
  await expect(development.locator('[data-agent="Tock"]')).toContainText("openai-codex/gpt-6-luna");
  const defaults = hire.locator("[data-preview-defaults]");
  await expect(defaults.locator('[data-default="responsible_member_id"]').first()).toContainText(
    `Management · Who pays: ${admin.name}`,
  );
  await expect(defaults).not.toContainText("mem_");
  await expect(defaults).not.toContainText("responsible_member_id");
  expect((await api(`/v1/teams?project_id=${project.id}`)).items).toHaveLength(0);

  await hire.getByRole("button", { name: "Hire Management", exact: true }).click();
  await expect(hire).toBeHidden();
  const tree = main.locator("[data-team-tree]");
  const branch = tree
    .locator("li")
    .filter({ has: page.locator('[data-team-node="Management"]') })
    .last();
  await expect(branch.locator('[data-team-node="Development"]')).toBeVisible();
  const teams = (await api(`/v1/teams?project_id=${project.id}`)).items;
  const hiredManagement = teams.find((team) => team.name === "Management");
  const hiredDevelopment = teams.find((team) => team.name === "Development");
  expect(hiredManagement).toMatchObject({
    harness: "claude_code",
    repo_access: "none",
    parent_team_id: null,
    template: { template: "gremlet", version: 1 },
  });
  expect(hiredDevelopment).toMatchObject({
    harness: "oh_my_pi",
    repo_access: "write",
    parent_team_id: hiredManagement.id,
    template: { template: "development-oh-my-pi", version: 1, child_key: "development" },
  });
});

test("smoke/TMW-124 saves a team as a template, publishes a team under it, and archives the template and brings it back", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Atlas", key: "ATL", repository },
  });
  const core = await api("/v1/teams", {
    method: "POST",
    status: 201,
    data: {
      project_id: project.id,
      name: "Core",
      harness: "codex",
      repo_access: "write",
      lead: { name: "Nib", role_description: "Leads the team.", model: "gpt-6-luna" },
    },
  });
  await signIn(page, platform);
  await page.goto(`${platform.origin}/teams/${core.id}`);
  const main = page.getByRole("main");
  await main.getByRole("tab", { name: "Settings", exact: true }).click();
  const save = main.locator("[data-save-as-template]");
  await expect(save.getByLabel("Save as")).toHaveValue("new");
  await expect(save.getByLabel("Short name")).toHaveValue("core");
  await save.getByLabel("Template name").fill("Core crew");
  await save.getByRole("button", { name: "Save the template", exact: true }).click();
  await expect(save.getByRole("status")).toContainText("Saved as Core crew, version 1.");
  expect(await api("/v1/templates/core")).toMatchObject({
    name: "Core crew",
    source: "authored",
    current_version: 1,
    version: { node: { harness: "codex", lead: { name: "Nib", model: "gpt-6-luna" } } },
  });

  await save.getByRole("link", { name: "Open the template", exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/settings/templates?template=core`);
  const view = main.locator('[data-template="core"]');
  await expect(view).toContainText("version 1, the current one");
  const entries = view.locator("[data-child-entries]");
  await entries
    .getByLabel("Template to add under it")
    .selectOption({ label: "Development on Codex" });
  await entries.getByRole("button", { name: "Add a team under it", exact: true }).click();
  const child = entries.locator('[data-child="development-codex"]');
  await child.getByLabel("Up to").fill("2");
  await expect(entries.locator("[data-unpublished]")).toContainText("1 change not published");
  await entries.getByRole("button", { name: "Publish version 2", exact: true }).click();
  await expect(view).toContainText("version 2, the current one");
  const versions = view.locator("[data-template-versions]");
  await expect(versions.locator('[data-version="2"]')).toContainText("Current");
  await expect(versions.locator('[data-version="1"]')).toContainText(`by ${admin.name}`);
  await expect(versions.locator('[data-version="1"] [data-version-hired]')).toHaveText("Not hired");
  expect((await api("/v1/templates/core")).version.children).toEqual([
    expect.objectContaining({
      template: "development-codex",
      version: 1,
      min_standing: 1,
      max_total: 2,
      project: "inherit",
    }),
  ]);

  await view.getByRole("button", { name: "Archive", exact: true }).click();
  const archive = page.getByRole("alertdialog", { name: "Archive Core crew?" });
  await archive.getByRole("button", { name: "Archive Core crew", exact: true }).click();
  await expect(archive).toBeHidden();
  await expect(view.getByRole("button", { name: "Bring back", exact: true })).toBeVisible();
  expect((await api("/v1/templates/core")).archived_at).toBeTruthy();
  const list = main.getByRole("list", { name: "Templates", exact: true });
  await expect(list.getByRole("button", { name: /Core crew/ })).toHaveCount(0);

  await view.getByRole("button", { name: "Bring back", exact: true }).click();
  await expect(view.getByRole("button", { name: "Archive", exact: true })).toBeVisible();
  await expect(list.getByRole("button", { name: /Core crew/ })).toBeVisible();
  expect((await api("/v1/templates/core")).archived_at ?? null).toBeNull();
});
