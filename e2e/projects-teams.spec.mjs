import themeCatalog from "../packages/tokens/src/themes.json" with { type: "json" };
import { admin, expect, test } from "./fixtures.mjs";

const repository = { provider: "git", remote_url: "https://git.example.test/acme/atlas.git" };

async function signIn(page, platform) {
  await page.goto(`${platform.origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill(admin.password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues`);
}

async function seedProject(api, name, key) {
  return api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name, key, repository },
  });
}

async function seedTeam(api, project, { name, lead, ...settings }) {
  return api("/v1/teams", {
    method: "POST",
    status: 201,
    data: {
      project_id: project.id,
      name,
      harness: "oh_my_pi",
      lead: { name: lead, role_description: "Leads the team." },
      ...settings,
    },
  });
}

test("smoke/US-08.1 creates projects with a plain remote and without a repository", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  await signIn(page, platform);
  for (const { name, key, remote } of [
    { name: "Atlas", key: "ATL", remote: repository.remote_url },
    { name: "Editorial", key: "EDIT" },
  ]) {
    await page.goto(`${platform.origin}/projects`);
    const main = page.getByRole("main");
    await main.getByRole("button", { name: "Add a project", exact: true }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByLabel("Project name", { exact: true }).fill(name);
    await dialog.getByLabel("Issue key prefix", { exact: true }).fill(key);
    if (remote) {
      await dialog.getByLabel("Default worker pool", { exact: true }).fill("mac-workers");
      await dialog.getByLabel("Repository URL", { exact: true }).fill(remote);
    }
    await dialog.getByRole("button", { name: "Create project", exact: true }).click();
    await expect(dialog).toBeHidden();

    const { items } = await api("/v1/projects");
    const saved = items.find((project) => project.name === name);
    expect(saved).toMatchObject({
      key,
      default_pool: remote ? "mac-workers" : null,
      repositories: remote ? [expect.objectContaining(repository)] : [],
    });
    await expect(page).toHaveURL(`${platform.origin}/projects/${saved.id}`);
    await expect(main.getByRole("heading", { name, exact: true })).toBeVisible();
    await expect(main.getByText(key, { exact: true })).toBeVisible();
    await expect(main.getByText(remote ?? "No repository", { exact: true })).toBeVisible();
  }
});

test("smoke/US-09.3 groups teams by project in reporting order and shows the lead's role", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await seedProject(api, "Atlas", "ATL");
  const otherProject = await seedProject(api, "Editorial", "EDIT");
  const management = await seedTeam(api, project, { name: "Management", lead: "Morgan" });
  const development = await seedTeam(api, project, {
    name: "Development",
    lead: "Pip",
    parent_team_id: management.id,
  });
  const writing = await seedTeam(api, otherProject, { name: "Writing", lead: "Ink" });
  await signIn(page, platform);
  await page.goto(`${platform.origin}/projects`);

  const main = page.getByRole("main");
  const managementLink = page.getByRole("link", { name: management.name, exact: true });
  const teams = main.getByRole("list").filter({ has: managementLink });
  await expect(teams.getByRole("link")).toHaveText([management.name, development.name]);
  const writingLink = main.getByRole("link", { name: writing.name, exact: true });
  await expect(writingLink).toBeVisible();
  const sidebar = page.getByRole("navigation", { name: "Workspace navigation" });
  const sidebarTeam = sidebar.getByRole("link", { name: development.name, exact: true });
  await expect(sidebarTeam).toBeVisible();
  await sidebar.getByRole("button", { name: "Collapse teams in Atlas" }).click();
  await expect(sidebarTeam).toBeHidden();
  await sidebar.getByRole("button", { name: "Expand teams in Atlas" }).click();
  await expect(sidebarTeam).toBeVisible();
  await main.getByRole("link", { name: project.name, exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/projects/${project.id}`);
  await expect(teams.getByRole("link")).toHaveText([management.name, development.name]);
  await expect(writingLink).toHaveCount(0);
  await teams.getByRole("link", { name: development.name, exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/teams/${development.id}`);
  await main.getByRole("tab", { name: "Roster", exact: true }).click();
  await expect(main.getByText("Pip", { exact: true }).first()).toBeVisible();
  await expect(main.getByText("Leads the team.", { exact: true })).toBeVisible();
  await api(`/v1/teams/${development.id}/update`, {
    method: "POST",
    data: { name: "Engineering" },
  });
  await expect(main.getByRole("heading", { name: "Engineering", exact: true })).toBeVisible();
  await expect(sidebar.getByRole("link", { name: "Engineering", exact: true })).toBeVisible();
});

test("smoke/US-09.2 saves repository access for one team without changing another", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await seedProject(api, "Atlas", "ATL");
  const management = await seedTeam(api, project, { name: "Management", lead: "Morgan" });
  const development = await seedTeam(api, project, {
    name: "Development",
    lead: "Pip",
    parent_team_id: management.id,
  });
  await signIn(page, platform);
  await page.goto(`${platform.origin}/teams/${development.id}`);

  const main = page.getByRole("main");
  await main.getByRole("tab", { name: "Settings", exact: true }).click();
  await main.getByLabel("Repository access", { exact: true }).selectOption("write");
  await main.getByRole("button", { name: "Save settings", exact: true }).click();

  await expect
    .poll(async () => (await api(`/v1/teams/${development.id}`)).repo_access)
    .toBe("write");
  expect((await api(`/v1/teams/${management.id}`)).repo_access).toBe("none");
});

test("smoke/US-10.1 saves a subagent's role, model and tools to the team roster", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await seedProject(api, "Atlas", "ATL");
  const team = await seedTeam(api, project, { name: "Development", lead: "Pip" });
  await signIn(page, platform);
  await page.goto(`${platform.origin}/teams/${team.id}`);

  const main = page.getByRole("main");
  await main.getByRole("tab", { name: "Roster", exact: true }).click();
  await main.getByRole("button", { name: "Add subagent", exact: true }).click();
  await main.getByLabel("Name", { exact: true }).fill("Code Reviewer");
  await main.getByLabel("Role", { exact: true }).fill("Reviews diffs.");
  await main.getByLabel("Model", { exact: true }).fill("claude-opus-5-5");
  await main.getByLabel("Tools", { exact: true }).fill("read, grep");
  await main.getByRole("button", { name: "Save agent", exact: true }).click();

  const readTeam = () => api(`/v1/teams/${team.id}`);
  await expect.poll(async () => (await readTeam()).config_revision).toBe(team.config_revision + 1);
  const saved = await readTeam();
  expect(saved.agents).toMatchObject([
    { name: "Pip", kind: "lead" },
    {
      name: "Code Reviewer",
      kind: "subagent",
      role_description: "Reviews diffs.",
      model: "claude-opus-5-5",
      tools: ["read", "grep"],
    },
  ]);
  await page.reload();
  await main.getByRole("tab", { name: "Roster", exact: true }).click();
  await expect(main.getByText("Code Reviewer", { exact: true }).first()).toBeVisible();
});

test("smoke/WP-37 applies all built-in themes in both modes and restores the selection", async ({
  page,
  platform,
}) => {
  test.setTimeout(90_000);
  await platform.setup();
  await page.emulateMedia({ colorScheme: "light" });
  await signIn(page, platform);
  const root = page.locator("html");
  const themeMenu = page.getByRole("button", { name: "Theme", exact: true });
  const choose = async (name) => {
    await themeMenu.click();
    await page.getByRole("menuitemradio", { name, exact: true }).click();
  };
  const hexColor = (value) => {
    const short = value.match(/^#([a-f0-9])\1([a-f0-9])\2([a-f0-9])\3$/i);
    return short ? new RegExp(`^(?:${value}|#${short.slice(1).join("")})$`, "i") : value;
  };
  const check = async (theme, mode) => {
    const { background, primary } = themeCatalog[theme].tokens[mode];
    await expect(root).toHaveAttribute("data-theme", theme);
    await expect(root).toHaveClass(new RegExp(`\\b${mode}\\b`));
    await expect(root).toHaveCSS("--background", hexColor(background));
    await expect(root).toHaveCSS("--primary", hexColor(primary));
    await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute("content", background);
  };

  await check("soot", "light");
  await page.emulateMedia({ colorScheme: "dark" });
  await check("soot", "dark");
  for (const [mode, label] of [
    ["light", "Light"],
    ["dark", "Dark"],
  ]) {
    await choose(label);
    for (const [theme, { name }] of Object.entries(themeCatalog)) {
      await choose(name);
      await check(theme, mode);
    }
  }
  await choose("Tide");
  await page.emulateMedia({ colorScheme: "light" });
  await page.reload();
  await check("tide", "dark");
});
