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

async function openWorkspace(page, platform, project) {
  await page.goto(`${platform.origin}/projects/${project.id}`);
  const main = page.getByRole("main");
  await main.getByRole("tab", { name: "Workspace", exact: true }).click();
  return main.getByRole("tabpanel", { name: "Workspace", exact: true });
}

async function openTeamPolicy(page, platform, team) {
  await page.goto(`${platform.origin}/teams/${team.id}`);
  const main = page.getByRole("main");
  await main.getByRole("tab", { name: "Settings", exact: true }).click();
  return main.getByRole("region", { name: "Workspace policy", exact: true });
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

test("smoke/US-08.2 shows the default policy and persists project sparse paths", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await seedProject(api, "Atlas", "ATL");
  const readPolicy = () => api(`/v1/projects/${project.id}/workspace-policy`);
  const defaults = {
    mode: { value: "worktree", source: "default" },
    repositories: [
      {
        remote_url: repository.remote_url,
        fetch: { value: "blobless", source: "default" },
        sparse_paths: [],
      },
    ],
  };
  expect(await readPolicy()).toMatchObject({ project: null, resolved: defaults });

  await signIn(page, platform);
  const workspace = await openWorkspace(page, platform, project);
  const effective = workspace
    .getByRole("heading", { name: "What applies to", exact: true })
    .locator("..");
  const definitions = effective.getByRole("definition");
  await expect(definitions.filter({ hasText: /A worktree per issue\s*Default/ })).toBeVisible();
  await expect(
    definitions.filter({ hasText: /History without old file contents\s*Default/ }),
  ).toBeVisible();
  const paths = ["apps/web", "packages/ui"];
  const pathsField = workspace.getByRole("textbox", { name: "Paths", exact: true });
  await pathsField.fill(paths.join("\n"));
  await workspace.getByRole("button", { name: "Save workspace policy", exact: true }).click();
  await expect.poll(async () => (await readPolicy()).project?.settings.sparse_paths).toEqual(paths);

  const { resolved } = await readPolicy();
  expect(resolved.repositories[0].sparse_paths).toEqual(
    paths.map((path) => ({ path, source: "project" })),
  );
  await expect(page).toHaveURL(`${platform.origin}/projects/${project.id}?tab=workspace`);
  await page.reload();
  await expect(pathsField).toHaveValue(paths.join("\n"));
});

test("smoke/US-19.3 shows unsupported checkout modes without letting an admin choose them", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await seedProject(api, "Atlas", "ATL");
  await signIn(page, platform);
  const workspace = await openWorkspace(page, platform, project);

  for (const name of [
    "A clone per issue, in a container",
    "One shared checkout",
    "A member’s existing checkout",
  ]) {
    const mode = workspace.getByRole("button", { name, exact: true });
    await expect(mode).toBeVisible();
    await expect(mode).toBeDisabled();
  }
  const worktree = workspace.getByRole("button", { name: "A worktree per issue", exact: true });
  await expect(worktree).toBeEnabled();
});

test("smoke/WP-37-policy-overrides resolves project, worker and team scopes and restores inheritance", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await seedProject(api, "Atlas", "ATL");
  const team = await seedTeam(api, project, { name: "Development", lead: "Pip" });
  const { token } = await api("/v1/enrollment-tokens", {
    method: "POST",
    status: 201,
    data: { pool: "workspace-policy" },
  });
  await platform.worker("policy-worker").enroll(token);
  const { items } = await api("/v1/workers");
  expect(items).toHaveLength(1);
  const [worker] = items;
  const policyPath = `/v1/projects/${project.id}/workspace-policy`;
  await api(policyPath, {
    method: "POST",
    data: { max_workspaces: 4, sparse_paths: ["apps/web"] },
  });
  const resolve = () =>
    api(
      `${policyPath}/resolved?${new URLSearchParams({ team_id: team.id, worker_id: worker.id })}`,
    );

  await signIn(page, platform);
  const workspace = await openWorkspace(page, platform, project);
  await workspace.getByRole("button", { name: "For a worker", exact: true }).click();
  const override = page.getByRole("dialog", { name: "For a worker", exact: true });
  await override.getByLabel("Worker", { exact: true }).selectOption(worker.id);
  await override.getByLabel("Most workspaces", { exact: true }).fill("3");
  await override.getByRole("textbox", { name: "Paths", exact: true }).fill("packages/ui");
  await override.getByRole("button", { name: "Save workspace policy", exact: true }).click();
  await expect
    .poll(async () => (await resolve()).max_workspaces)
    .toEqual({
      value: 3,
      source: "worker",
    });

  const teamPolicy = await openTeamPolicy(page, platform, team);
  await teamPolicy.getByLabel("Most workspaces", { exact: true }).fill("2");
  await teamPolicy.getByRole("textbox", { name: "Paths", exact: true }).fill("docs");
  await teamPolicy.getByRole("button", { name: "Save workspace policy", exact: true }).click();
  await expect
    .poll(async () => (await resolve()).max_workspaces)
    .toEqual({
      value: 2,
      source: "team",
    });

  await teamPolicy.getByLabel("Preview on a worker", { exact: true }).selectOption(worker.id);
  const preview = teamPolicy
    .getByRole("heading", { name: "Effective policy on this worker", exact: true })
    .locator("..");
  const mostWorkspaces = preview.getByText("Most workspaces", { exact: true }).locator("..");
  await expect(mostWorkspaces.getByRole("definition")).toContainText(/2\s*Team/);
  const paths = [
    { path: "apps/web", source: "Project" },
    { path: "packages/ui", source: "Worker" },
    { path: "docs", source: "Team" },
  ];
  for (const { path, source } of paths) {
    const item = preview.getByRole("listitem").filter({ hasText: path });
    await expect(item.getByText(source, { exact: true })).toBeVisible();
  }
  expect((await resolve()).repositories[0].sparse_paths).toEqual(
    paths.map(({ path, source }) => ({ path, source: source.toLowerCase() })),
  );

  await teamPolicy.getByRole("button", { name: "Clear override", exact: true }).click();
  await teamPolicy.getByRole("button", { name: "Confirm clear", exact: true }).click();
  await expect
    .poll(async () => (await resolve()).max_workspaces)
    .toEqual({
      value: 3,
      source: "worker",
    });
  await expect(mostWorkspaces.getByRole("definition")).toContainText(/3\s*Worker/);
  await expect(preview.getByText("docs", { exact: true })).toHaveCount(0);

  await openWorkspace(page, platform, project);
  await workspace
    .getByRole("button", { name: `Edit override for ${worker.hostname}`, exact: true })
    .click();
  await override.getByRole("button", { name: "Clear override", exact: true }).click();
  await override.getByRole("button", { name: "Confirm clear", exact: true }).click();
  await expect
    .poll(async () => (await resolve()).max_workspaces)
    .toEqual({
      value: 4,
      source: "project",
    });
});

test("smoke/WP-37-policy-member-fixture renders policy values without editing controls", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await seedProject(api, "Atlas", "ATL");
  const team = await seedTeam(api, project, { name: "Development", lead: "Pip" });
  const policyPath = `/v1/projects/${project.id}/workspace-policy`;
  await api(policyPath, {
    method: "POST",
    data: { sparse_paths: ["apps/web"] },
  });
  await api(policyPath, {
    method: "POST",
    data: { team_id: team.id, sparse_paths: ["docs"] },
  });
  await signIn(page, platform);

  await page.route("**/v1/session", async (route) => {
    const response = await route.fetch();
    const session = await response.json();
    await route.fulfill({
      response,
      json: {
        ...session,
        organizations: session.organizations.map((organization) => ({
          ...organization,
          role: "member",
        })),
      },
    });
  });

  const workspace = await openWorkspace(page, platform, project);
  await expect(workspace.getByText("apps/web", { exact: true }).first()).toBeVisible();
  await expect(workspace.getByRole("button", { name: "Save workspace policy" })).toHaveCount(0);
  await expect(workspace.getByRole("button", { name: "Reset project policy" })).toHaveCount(0);
  await expect(workspace.getByRole("button", { name: "For a worker" })).toHaveCount(0);
  await expect(workspace.getByRole("button", { name: "For a team" })).toHaveCount(0);

  const teamPolicy = await openTeamPolicy(page, platform, team);
  await expect(teamPolicy.getByText("apps/web", { exact: true })).toBeVisible();
  await expect(teamPolicy.getByText("docs", { exact: true })).toBeVisible();
  await expect(teamPolicy.getByRole("button", { name: "Save workspace policy" })).toHaveCount(0);
  await expect(teamPolicy.getByRole("button", { name: "Clear override" })).toHaveCount(0);
});

test("smoke/WP-37-reporting groups teams by project in reporting order", async ({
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
