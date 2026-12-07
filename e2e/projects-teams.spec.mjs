import { writeFile } from "node:fs/promises";
import { resolve } from "node:path";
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
    const dialog = page.getByRole("dialog", { name: "Add a project", exact: true });
    await dialog.getByLabel("Project name", { exact: true }).fill(name);
    await dialog.getByLabel("Issue key prefix", { exact: true }).fill(key);
    if (remote) {
      await dialog.getByLabel("Default worker pool", { exact: true }).fill("mac-workers");
      await dialog.getByLabel("Repository URL", { exact: true }).fill(remote);
    }
    await dialog.getByRole("button", { name: "Create project", exact: true }).click();
    await expect(dialog.locator('[data-step="staffing"]')).toContainText(`${name} is created.`);
    if (remote) {
      await dialog.getByRole("button", { name: `Hire into ${name}`, exact: true }).click();
      const hire = page.getByRole("dialog", { name: `Hire into ${name}`, exact: true });
      await expect(hire.getByRole("radio", { name: /^Blank team/ })).toBeChecked();
      await hire.getByRole("button", { name: "Cancel", exact: true }).click();
      const setup = dialog.locator('[data-step="setup"]');
      await expect(setup).toContainText("issues nobody assigns wait unassigned");
      await setup.getByLabel("Measure").selectOption({ label: "Run time (hours)" });
      await setup.getByLabel("Period").selectOption({ label: "Week" });
      await setup.getByLabel("Limit").fill("10");
      await setup.getByRole("button", { name: `Save and open ${name}`, exact: true }).click();
    } else {
      await dialog.getByRole("button", { name: "Not now", exact: true }).click();
      await dialog.getByRole("button", { name: "Skip", exact: true }).click();
    }
    await expect(dialog).toBeHidden();

    const { items } = await api("/v1/projects");
    const saved = items.find((project) => project.name === name);
    expect(saved).toMatchObject({
      key,
      default_pool: remote ? "mac-workers" : null,
      repositories: remote ? [expect.objectContaining(repository)] : [],
    });
    const budgets = (await api("/v1/budgets")).items.filter(
      (budget) => budget.scope === "project" && budget.scope_id === saved.id,
    );
    expect(budgets).toEqual(
      remote
        ? [expect.objectContaining({ metric: "run_seconds", period: "week", limit: 36000 })]
        : [],
    );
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
  const chart = main.locator("[data-team-tree]");
  await expect(chart.locator("[data-team-node] a").first()).toHaveText(management.name);
  await expect(
    chart.getByRole("link", { name: new RegExp(`^(${management.name}|${development.name})$`) }),
  ).toHaveText([management.name, development.name]);
  await expect(writingLink).toHaveCount(0);
  await chart.getByRole("link", { name: development.name, exact: true }).click();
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
  await main.getByLabel("Model", { exact: true }).fill("anthropic/claude-opus-5-5");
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
      model: "anthropic/claude-opus-5-5",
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

test("smoke/team-first-run a new organization pairs a computer, adds a project and a team in the browser, and the team's first issue runs to the end", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(150_000);
  const api = await platform.setup();
  await api("/v1/organization/keys", {
    method: "POST",
    data: { harness: "codex", api_key: "e2e-not-a-real-key" },
  });
  const script = resolve(scratch, "first-team-script.json");
  await writeFile(
    script,
    JSON.stringify({
      lead: [{ when: "Say hello", steps: [{ do: "say", text: "first-team-mark" }] }],
      subagents: [],
    }),
  );
  await signIn(page, platform);
  const main = page.getByRole("main");

  await page.goto(`${platform.origin}/workers`);
  await main.getByRole("button", { name: "Add worker", exact: true }).click();
  const workerDialog = page.getByRole("dialog", { name: "Add worker", exact: true });
  const pairing = platform.worker("first-team").pair();
  await expect.poll(() => pairing.stdout.includes("Pairing code:")).toBe(true);
  await workerDialog
    .getByLabel("Pairing code")
    .fill(pairing.stdout.match(/Pairing code: (\S+)/)[1]);
  await workerDialog.getByRole("button", { name: "Look up the computer", exact: true }).click();
  await workerDialog
    .getByRole("checkbox", { name: "I am setting this computer up right now." })
    .check();
  await workerDialog.getByRole("button", { name: "Confirm pairing", exact: true }).click();
  await expect(
    workerDialog.getByText("Paired as your personal worker", { exact: true }),
  ).toBeVisible();
  await expect.poll(() => pairing.status).toBe(0);
  await workerDialog.getByRole("button", { name: "Done", exact: true }).click();
  platform.worker("first-team").run("--stub-harness", stub.program, "--stub-script", script);
  await expect.poll(async () => (await api("/v1/workers")).items[0]?.status).toBe("online");

  await page.goto(`${platform.origin}/projects`);
  await main.getByRole("button", { name: "Add a project", exact: true }).click();
  const projectDialog = page.getByRole("dialog", { name: "Add a project", exact: true });
  await projectDialog.getByLabel("Project name").fill("Shop");
  await projectDialog.getByLabel("Issue key prefix").fill("SHOP");
  await projectDialog.getByRole("button", { name: "Create project", exact: true }).click();
  await projectDialog.getByRole("button", { name: "Not now", exact: true }).click();
  await projectDialog.getByRole("button", { name: "Skip", exact: true }).click();
  await expect(main.getByRole("heading", { name: "Shop", level: 1 })).toBeVisible();
  await expect(main.getByText(/^No teams yet\./)).toBeVisible();

  await main.getByRole("button", { name: "Hire a team", exact: true }).click();
  const teamDialog = page.getByRole("dialog", { name: "Hire into Shop", exact: true });
  await expect(teamDialog.getByRole("radio", { name: /^Blank team/ })).toBeChecked();
  await teamDialog.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(teamDialog.getByLabel("Repository access")).toHaveValue("write");
  await teamDialog.getByLabel("Team name").fill("Core team");
  await teamDialog.getByLabel("Harness").selectOption({ label: "Codex CLI" });
  await expect(teamDialog.getByLabel("Lead's model")).toHaveAttribute(
    "placeholder",
    "For example gpt-6-luna",
  );
  await teamDialog.getByLabel("Lead's model").fill("gpt-6-luna");
  await teamDialog.getByLabel("Effort").selectOption("low");
  await teamDialog.getByRole("button", { name: "Hire Core team", exact: true }).click();
  await expect(teamDialog).toBeHidden();
  await expect(main.getByRole("link", { name: "Core team", exact: true })).toBeVisible();
  const [team] = (await api("/v1/teams")).items;
  expect(team).toMatchObject({ name: "Core team", harness: "codex", repo_access: "write" });
  expect(team.agents[0]).toMatchObject({
    kind: "lead",
    name: "Lead",
    model: "gpt-6-luna",
    effort: "low",
  });

  await page.keyboard.press(process.platform === "darwin" ? "Meta+k" : "Control+k");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox").fill("Say hello");
  await expect(palette.getByRole("option", { name: "New issue: Say hello" })).toBeVisible();
  await palette.getByRole("combobox").press("Enter");
  const composer = page.getByRole("dialog", { name: "New issue" });
  await composer.getByLabel("Project", { exact: true }).selectOption({ label: "Shop" });
  await composer.getByLabel("Team", { exact: true }).selectOption({ label: "Core team" });
  await composer
    .getByLabel("What needs doing?")
    .press(process.platform === "darwin" ? "Meta+Enter" : "Control+Enter");
  await expect(composer).toBeHidden();
  await expect(page).toHaveURL(`${platform.origin}/issues?issue=SHOP-1`);
  const log = page.getByRole("log", { name: "Conversation" });
  await expect(log.getByText("first-team-mark", { exact: true })).toBeVisible({ timeout: 40_000 });
  const [issue] = (await api("/v1/issues")).items;
  await expect
    .poll(async () => (await api(`/v1/runs?issue=${issue.id}`)).items[0]?.outcome, {
      timeout: 40_000,
    })
    .toBe("finished");
  expect((await api(`/v1/runs?issue=${issue.id}`)).items[0].team_id).toBe(team.id);
});

test("smoke/reporting-tree shows a project's teams as a tree under the member they report to, and changes a reporting line and archives a team from it", async ({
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
    repo_access: "write",
  });
  await seedTeam(api, project, {
    name: "Review",
    lead: "Quill",
    parent_team_id: management.id,
    repo_access: "read",
  });
  await api(`/v1/teams/${development.id}/agents`, {
    method: "POST",
    status: 201,
    data: {
      name: "Bolt",
      role_description: "Writes the tests.",
      model: "anthropic/haiku",
      effort: "low",
    },
  });
  const issue = await api("/v1/issues", {
    method: "POST",
    status: 201,
    data: { title: "Ship the tree", project_id: project.id, assignee_team_id: development.id },
  });
  await signIn(page, platform);
  await page.goto(`${platform.origin}/projects/${project.id}`);
  const main = page.getByRole("main");
  const tree = main.locator("[data-team-tree]");
  const node = (name) => tree.locator(`[data-team-node="${name}"]`);

  await expect(tree.locator("[data-person]")).toContainText(admin.name);
  await expect(tree.locator("[data-person]")).toContainText("Owner · responsible for 3 teams");
  await expect(node("Management").locator("[data-team-status]")).toHaveText("Free");
  await expect(node("Management")).toContainText("No open issue");
  await expect(node("Development").locator("[data-current-issue]")).toHaveText(
    `${issue.key}Ship the tree`,
  );
  await expect(node("Development")).toContainText("2 agents");
  await expect(node("Review")).toContainText("Reads only");
  await expect(node("Development")).not.toContainText("Reads only");

  await node("Development")
    .getByRole("button", { name: /2 agents/ })
    .click();
  const roster = node("Development").locator("[data-roster]");
  await expect(roster.locator('[data-agent="Pip"]')).toContainText("Pip · Leads the team.");
  await expect(roster.locator('[data-agent="Bolt"]')).toHaveText(
    "Bolt · Writes the tests. · anthropic/haiku · low",
  );

  const branch = tree
    .locator("li")
    .filter({ has: page.locator('[data-team-node="Management"]') })
    .last();
  await expect(branch.locator("[data-team-node]")).toHaveCount(3);
  const fold = branch.getByRole("button", { name: /^2 teams/ });
  await fold.click();
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await expect(fold).toHaveText("2 teams · 1 open issue");
  await expect(node("Development")).toHaveCount(0);
  await fold.click();

  await node("Review").getByRole("button", { name: "Actions for Review" }).click();
  await page
    .getByRole("menu", { name: "Actions for Review" })
    .getByRole("menuitem", { name: "Change who it reports to" })
    .click();
  const move = page.getByRole("dialog", { name: "Change who Review reports to" });
  await move.getByLabel("Review reports to").selectOption({ label: "Development" });
  await move.getByRole("button", { name: "Report to Development" }).click();
  await expect(move).toBeHidden();
  const development_ = tree
    .locator("li")
    .filter({ has: page.locator('[data-team-node="Development"]') })
    .last();
  await expect(development_.locator('[data-team-node="Review"]')).toBeVisible();

  await node("Development").getByRole("button", { name: "Actions for Development" }).click();
  await page
    .getByRole("menu", { name: "Actions for Development" })
    .getByRole("menuitem", { name: "Archive team" })
    .click();
  const refused = page.getByRole("alertdialog", { name: "Archive Development?" });
  await expect(refused.locator("[data-archive-refused]")).toContainText(
    "Teams still report to Development: Review.",
  );
  await expect(refused.getByRole("button", { name: "Archive Development" })).toHaveCount(0);
  await refused.getByRole("button", { name: "Cancel" }).click();

  await node("Review").getByRole("button", { name: "Actions for Review" }).click();
  await page
    .getByRole("menu", { name: "Actions for Review" })
    .getByRole("menuitem", { name: "Archive team" })
    .click();
  const archive = page.getByRole("alertdialog", { name: "Archive Review?" });
  await archive.getByRole("button", { name: "Archive Review" }).click();
  await expect(archive).toBeHidden();
  await expect(node("Review")).toHaveCount(0);
  const archived = main.locator("[data-archived-teams]");
  await archived.getByText("1 archived team").click();
  await expect(archived.getByRole("link", { name: "Review" })).toBeVisible();

  await node("Management").getByRole("button", { name: "Actions for Management" }).click();
  await page
    .getByRole("menu", { name: "Actions for Management" })
    .getByRole("menuitem", { name: "Hire a team under it" })
    .click();
  const hire = page.getByRole("dialog", { name: /^Hire into / });
  await expect(hire).toContainText("The new team reports to Management.");
  await hire.getByRole("button", { name: "Continue", exact: true }).click();
  await hire.getByLabel("Team name").fill("Docs");
  await hire.getByRole("button", { name: "Hire Docs", exact: true }).click();
  await expect(hire).toBeHidden();
  await expect(branch.locator('[data-team-node="Docs"]')).toBeVisible();
  const docs = (await api(`/v1/teams?project_id=${project.id}`)).items.find(
    (team) => team.name === "Docs",
  );
  expect(docs.parent_team_id).toBe(management.id);
});

test("smoke/settings-fit keeps Settings in view at 1280x720 while a long list of projects and teams scrolls", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  for (const [name, key] of [
    ["Atlas", "ATL"],
    ["Beacon", "BCN"],
    ["Comet", "CMT"],
  ]) {
    const project = await seedProject(api, name, key);
    for (const team of ["Management", "Platform", "Development", "Docs"]) {
      await seedTeam(api, project, { name: `${name} ${team}`, lead: "Pip" });
    }
  }
  await page.setViewportSize({ width: 1280, height: 720 });
  await signIn(page, platform);
  const sidebar = page.getByRole("navigation", { name: "Workspace navigation" });
  const projects = sidebar.locator("[data-project-navigation]");
  await expect(projects.getByRole("link", { name: "Comet Docs" })).toBeAttached();
  expect(await projects.evaluate((list) => list.scrollHeight > list.clientHeight)).toBe(true);
  for (const name of ["Workers", "Usage", "Settings"]) {
    await expect(sidebar.getByRole("link", { name, exact: true })).toBeInViewport({ ratio: 1 });
  }
  await sidebar.getByRole("link", { name: "Settings", exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`^${platform.origin}/settings`));
});
