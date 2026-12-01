import { admin, expect, test } from "./fixtures.mjs";

test("smoke/US-12.1 creates and assigns a one-sentence issue from the command palette", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const create = (path, data) => api(path, { method: "POST", status: 201, data });
  const atlas = await create("/v1/projects", { name: "Atlas", key: "ATL" });
  const editorial = await create("/v1/projects", { name: "Editorial", key: "EDIT" });
  const addTeam = (project, name) =>
    create("/v1/teams", {
      project_id: project.id,
      name,
      harness: "oh_my_pi",
      lead: { name: `${name} lead` },
    });
  const management = await addTeam(atlas, "Management");
  await addTeam(editorial, "Writing");

  await page.goto(`${platform.origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill(admin.password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues`);
  await expect(page.getByRole("button", { name: "Command palette" })).toBeVisible();

  await page.keyboard.press(process.platform === "darwin" ? "Meta+k" : "Control+k");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await expect(palette).toBeVisible();
  const search = palette.getByRole("combobox");
  await expect(search).toBeFocused();
  const title = "Organize the upcoming release";
  await search.fill(title);
  await expect(palette.getByRole("option", { name: `New issue: ${title}` })).toBeVisible();
  await search.press("Enter");

  const composer = page.getByRole("dialog", { name: "New issue" });
  await expect(composer.getByLabel("What needs doing?")).toHaveValue(title);
  await composer.getByLabel("Project", { exact: true }).selectOption({ label: "Editorial" });
  await expect(
    composer.getByLabel("Team", { exact: true }).getByRole("option", { name: "Writing" }),
  ).toHaveCount(1);
  await expect(
    composer.getByLabel("Team", { exact: true }).getByRole("option", { name: "Management" }),
  ).toHaveCount(0);
  await composer.getByLabel("Project", { exact: true }).selectOption({ label: "Atlas" });
  await composer.getByLabel("Team", { exact: true }).selectOption({ label: "Management" });
  await composer.getByLabel("Priority", { exact: true }).selectOption("high");
  await composer
    .getByLabel("What needs doing?")
    .press(process.platform === "darwin" ? "Meta+Enter" : "Control+Enter");
  await expect(composer).toBeHidden();
  await expect(page).toHaveURL(`${platform.origin}/issues?issue=ATL-1`);
  await expect(page.getByRole("heading", { name: title, level: 2 })).toBeVisible();

  const { items } = await api(`/v1/issues?project_id=${atlas.id}`);
  expect(items).toEqual([
    expect.objectContaining({
      key: "ATL-1",
      title,
      project_id: atlas.id,
      assignee_team_id: management.id,
      priority: "high",
    }),
  ]);
});
