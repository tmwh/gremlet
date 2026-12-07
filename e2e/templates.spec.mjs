import { admin, expect, test } from "./fixtures.mjs";

const repository = { provider: "git", remote_url: "https://git.example.test/acme/atlas.git" };

async function signIn(page, platform) {
  await page.goto(`${platform.origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill(admin.password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues`);
}

test("smoke/template-versions saves a team as a template, publishes a team under it, and archives the template and brings it back", async ({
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

// ORG-1: a team hired from a template is a copy that names its template, and a later version of
// the template does not reach it.
test("smoke/ORG-1 a later version of a template does not change the team hired from it", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Atlas", key: "ATL", repository },
  });
  const crew = (harness, repoAccess) => ({
    node: {
      name: "Release crew",
      harness,
      repo_access: repoAccess,
      disciplines: ["release"],
      lead: { name: "Bolt", role_description: "Ships it." },
    },
    note: harness === "codex" ? "Moves the crew to Codex." : "",
  });
  await api("/v1/templates", {
    method: "POST",
    status: 201,
    data: { slug: "release-crew", name: "Release crew", version: crew("claude_code", "read") },
  });
  const preview = await api("/v1/templates/release-crew/instantiate-preview", {
    method: "POST",
    data: { project_id: project.id },
  });
  await api("/v1/templates/release-crew/instantiate", {
    method: "POST",
    data: { project_id: project.id, preview_hash: preview.hash },
  });
  const [team] = (await api(`/v1/teams?project_id=${project.id}`)).items;
  expect(team).toMatchObject({
    harness: "claude_code",
    repo_access: "read",
    template: { template: "release-crew", version: 1 },
  });

  await signIn(page, platform);
  await page.goto(`${platform.origin}/teams/${team.id}?tab=settings`);
  const origin = page.locator('[data-template-origin="release-crew"]');
  await expect(origin).toContainText("Hired from release-crew v1.");
  await expect(origin.locator('[data-from-template="harness"]')).toContainText("Claude Code");
  await expect(origin.locator('[data-from-template="repo_access"]')).toContainText("Read only");

  await api("/v1/templates/release-crew/publish", {
    method: "POST",
    data: { version: crew("codex", "write") },
  });
  expect(await api("/v1/templates/release-crew")).toMatchObject({ current_version: 2 });

  await page.reload();
  await expect(origin).toContainText("Hired from release-crew v1.");
  await expect(origin.locator('[data-from-template="harness"]')).toContainText("Claude Code");
  await expect(origin.locator('[data-from-template="harness"]')).toContainText("From the template");
  await expect(origin.locator('[data-from-template="repo_access"]')).toContainText("Read only");
  expect(await api(`/v1/teams/${team.id}`)).toMatchObject({
    harness: "claude_code",
    repo_access: "read",
    template: { template: "release-crew", version: 1 },
  });
});
