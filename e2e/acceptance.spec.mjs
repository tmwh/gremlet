import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdir, readdir, readFile, stat, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { admin, expect, test } from "./fixtures.mjs";
import { freePort, host, release } from "./install.mjs";
import { checkMemberCli } from "./member-cli.mjs";
import { registry } from "./registry.mjs";
import { createIssue, pairWorker, runs, signIn, startRunWorker } from "./runs.mjs";
import { checkPreviousWorker } from "./worker-compatibility.mjs";

async function fillSetup(page, code) {
  await page.getByLabel("Setup code").fill(code);
  await page.getByLabel("Full name").fill(admin.name);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password", { exact: true }).fill(admin.password);
  await page.getByLabel("Organization name").fill(admin.organization.name);
  await expect(page.getByLabel("Organization slug")).toHaveValue("acceptance");
  await expect(page.getByLabel("Issue key prefix")).toHaveValue("ACC");
  await page.getByLabel("Organization slug").fill(admin.organization.slug);
  await page.getByLabel("Issue key prefix").fill(admin.organization.issue_prefix);
}

const implemented = new Set();
function acceptance(id, title, run, register = test) {
  assert(!implemented.has(id), `Duplicate test for ${id}`);
  implemented.add(id);
  register(`${id} ${title}`, run);
}

// A worker in `pool` running with the stub harness; returns its id once it is online. A shared
// worker is enrolled with a token and runs attempts in containers, as a shared worker must
// (architecture section 7.2); any other is the owner's personal worker, paired, running them on
// the host.
async function stubWorker(
  platform,
  api,
  name,
  pool,
  stub,
  { script = stub.script, shared = false } = {},
) {
  const worker = platform.worker(name);
  let id;
  if (shared) {
    const { token } = await api("/v1/enrollment-tokens", {
      method: "POST",
      status: 201,
      data: { pool },
    });
    await worker.enroll(token);
    worker.run("--runtime", "container", "--stub-harness", stub.program, "--stub-script", script);
    id = (await worker.cli("status")).match(/Worker:\s+(\S+)/)[1];
  } else {
    id = await pairWorker(platform, api, name, { pool });
    worker.run("--stub-harness", stub.program, "--stub-script", script);
  }
  await expect
    .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === id)?.status)
    .toBe("online");
  return id;
}

// The worker's login for a harness, or undefined while it has none.
async function login(api, workerId, harness) {
  const { items } = await api(`/v1/workers/logins?worker_id=${workerId}`);
  return items.find((item) => item.harness === harness);
}

// Reads the provider notice of a worker's login for a harness and acknowledges it, typing the
// confirmation a risk notice asks for. Returns the notice and the login it created.
async function acknowledge(api, workerId, harness, provider) {
  const named = provider ? { provider } : {};
  const query = new URLSearchParams({ worker_id: workerId, harness, ...named });
  const notice = await api(`/v1/workers/logins/notice?${query}`);
  const login = await api("/v1/workers/logins/acknowledge", {
    method: "POST",
    data: {
      worker_id: workerId,
      harness,
      ...named,
      notice_version: notice.version,
      ...(notice.confirmation ? { confirmation: notice.confirmation } : {}),
    },
  });
  return { notice, login };
}

// Signs a worker in to a harness through the sign-in terminal, typing the stub's code.
async function signInOnWorker(platform, api, workerId, harness, provider) {
  const terminal = await api("/v1/workers/logins/sign-in", {
    method: "POST",
    status: 201,
    data: { worker_id: workerId, harness, ...(provider ? { provider } : {}) },
  });
  const socket = new WebSocket(platform.origin.replace(/^http/, "ws") + terminal.stream_path, [
    "gremlet-terminal.v1",
    terminal.ticket,
  ]);
  socket.binaryType = "arraybuffer";
  return new Promise((resolve, reject) => {
    let seen = "";
    socket.onerror = () =>
      reject(new Error(`the sign-in terminal failed after: ${JSON.stringify(seen)}`));
    socket.onmessage = ({ data }) => {
      if (typeof data === "string") return resolve({ end: JSON.parse(data), seen });
      seen += Buffer.from(data).toString();
      if (seen.includes("paste the code here") && !seen.includes("\u0000typed")) {
        seen += "\u0000typed";
        socket.send(Buffer.from("4321\r"));
      }
    };
  });
}

// The team, the organization's key and the issue of one run: a codex team in a new project
// whose issue's title is what the stub's script answers to.
async function stubRun(api, { pool, title }) {
  const create = (path, data) => api(path, { method: "POST", status: 201, data });
  const project = await create("/v1/projects", { name: "Core", key: "CORE", default_pool: pool });
  await api("/v1/organization/keys", {
    method: "POST",
    data: { harness: "codex", api_key: "e2e-not-a-real-key" },
  });
  const team = await create("/v1/teams", {
    project_id: project.id,
    name: "Builders",
    harness: "codex",
    lead: { name: "Lead" },
  });
  return create("/v1/issues", { project_id: project.id, title, assignee_team_id: team.id });
}

test("smoke/config rejects missing and malformed settings at startup", async ({
  configServer,
  scratch,
}) => {
  async function rejects(vars, diagnostic, ...args) {
    const result = await configServer(vars, ...args);
    expect(result.code).toBe(2);
    expect(result.stderr).toMatch(diagnostic);
  }
  await rejects(
    {},
    /DATABASE_URL \(or GREMLET_DATABASE_URL.*\) is not set: expected a URL of the form postgres:\/\/user:password@host:5432\/database/,
  );
  const diagnostic =
    /DATABASE_URL \(or GREMLET_DATABASE_URL.*\): expected a URL of the form postgres:\/\/user:password@host:5432\/database/;
  await rejects({ GREMLET_DATABASE_URL: "sqlite://invalid" }, diagnostic);
  const file = resolve(scratch, "invalid.toml");
  await writeFile(file, 'database_url = "sqlite://invalid"\n');
  await rejects({}, diagnostic, "--config", file);
  const database = { DATABASE_URL: "postgres://gremlet@127.0.0.1:9/none" };
  await rejects(database, /no master key: .*GREMLET_MASTER_KEY/);
  const malformed = "c2hvcnQtbWFya2Vy";
  const result = await configServer({ ...database, GREMLET_MASTER_KEY: malformed });
  expect(result.code).toBe(2);
  expect(result.stderr).toMatch(/the master key is malformed/);
  expect(result.stderr).not.toContain(malformed);
});

// Docker is a stand-in that starts the real server with the installation's own .env (install.mjs).
acceptance(
  "US-01.1",
  "installs from the release assets, asking only the address, and the setup code opens the instance",
  async ({ postgres, scratch }) => {
    const database = await postgres();
    const machine = await host(scratch, { databaseUrl: database.url });
    const assets = await release(resolve(scratch, "assets"));
    const port = await freePort();
    const directory = resolve(machine.home, "gremlet");
    try {
      const started = Date.now();
      const installed = await machine.install(
        ["--address", "localhost", "--port", String(port), "--dir", directory],
        { GREMLET_RELEASE_BASE: assets.directory },
      );
      assert.equal(installed.code, 0, installed.stderr);
      assert(Date.now() - started < 120_000, "the platform answers /healthz within two minutes");
      assert.match(installed.stdout, new RegExp("is running at http://localhost:" + port));
      assert.equal((await fetch("http://127.0.0.1:" + port + "/healthz")).status, 200);

      assert.deepEqual((await readdir(directory)).sort(), [".env", "compose.yaml"]);
      assert.deepEqual(await readdir(machine.home), ["gremlet"], "nothing else is installed");
      assert.equal((await stat(resolve(directory, ".env"))).mode & 0o777, 0o600);
      const settings = await readFile(resolve(directory, ".env"), "utf8");
      assert.match(settings, /^GREMLET_MASTER_KEY=[A-Za-z0-9+/]{43}=$/m);
      assert.match(settings, /^POSTGRES_PASSWORD=[A-Za-z0-9]{32}$/m);
      assert.match(settings, new RegExp("^GREMLET_IMAGE=" + assets.reference + "$", "m"));
      assert.deepEqual(await machine.calls(), ["pull", "up " + assets.reference]);

      const code = installed.stdout.match(/one-time setup code: (\S+)/)?.[1];
      assert(code, "the installer prints the one-time setup code");
      const response = await fetch("http://127.0.0.1:" + port + "/v1/setup", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ...admin, client: "cli", setup_code: code }),
      });
      assert.equal(response.status, 201, "the printed code creates the first administrator");
    } finally {
      await machine.stop();
    }
  },
);

acceptance(
  "US-01.5",
  "serves the compiled web app from the server origin",
  async ({ page, platform }) => {
    const response = await page.goto(platform.origin);
    expect(response?.status()).toBe(200);
    await expect(page.getByRole("heading", { name: "Set up Gremlet" })).toBeVisible();
    expect(new URL(page.url()).origin).toBe(platform.origin);
  },
);

acceptance(
  "US-02.2",
  "rejects a wrong or used setup code and redirects to sign-in",
  async ({ page, browser, platform }) => {
    const setup = `${platform.origin}/setup`;
    const unauthorized = [];
    page.on("response", (response) => {
      if (response.status() === 401) unauthorized.push(response.url());
    });
    await page.goto(setup);
    await fillSetup(page, "WRONG-SETUP-CODE");
    expect(unauthorized).toEqual([]);
    await page.getByRole("button", { name: "Create workspace" }).click();
    await expect(page.getByRole("alert")).toContainText("check the current setup code");
    expect(await platform.call("/v1/setup")).toEqual({ required: true });

    await page.getByLabel("Setup code").fill(platform.setupCode);
    await page.getByRole("button", { name: "Create workspace" }).click();
    await expect(page).toHaveURL(`${platform.origin}/welcome`);
    expect(await platform.call("/v1/setup")).toEqual({ required: false });
    await platform.call("/v1/setup", {
      method: "POST",
      status: 409,
      data: { ...admin, client: "cli", setup_code: platform.setupCode },
    });

    const outsider = await browser.newPage();
    try {
      await outsider.goto(setup);
      await expect(outsider).toHaveURL(`${platform.origin}/sign-in`);
      await expect(outsider.getByRole("heading", { name: "Sign in" })).toBeVisible();
    } finally {
      await outsider.close();
    }
  },
);

acceptance(
  "US-06.1",
  "enrolls from a token file into its pool and passes doctor",
  async ({ platform }) => {
    const api = await platform.setup();
    const { token } = await api("/v1/enrollment-tokens", {
      method: "POST",
      status: 201,
      data: { pool: "acceptance-pool" },
    });
    const worker = platform.worker("enrolled");
    await worker.enroll(token);
    // Nothing signs but the running worker, so with none running the doctor
    // reports the platform's verdict from that worker and skips it here.
    const report = await worker.cli("doctor");
    expect(report).toMatch(
      /^skip\s+authentication\s+not checked: no worker is running; only the running worker signs with its key/m,
    );
    expect(report).not.toMatch(/^(fail|warn)\s+/m);
    if (process.platform === "linux") {
      expect(await worker.cli("doctor", "--runtime", "container")).toMatch(
        /^ok\s+runtime\s+attempts run in containers/m,
      );
    }
    const { items } = await api("/v1/workers");
    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({ pool: "acceptance-pool", owner_member_id: null });
    expect(await worker.cli("status")).toContain(items[0].id);
  },
);

const withGitHub = test.extend({
  githubSeed: async ({ browserName: _browserName }, use) => {
    await use({ repositories: [{ owner: "acme", name: "shop", branches: [{ name: "main" }] }] });
  },
  platformEnv: async ({ githubFake }, use) => {
    await use((origin) => ({
      GREMLET_PUBLIC_URL: origin,
      GREMLET_GITHUB_URL: githubFake.url,
      GREMLET_GITHUB_API_URL: githubFake.url,
    }));
  },
});

acceptance(
  "US-08.1",
  "adds a project with a repository through the GitHub App, setting its prefix and pool, and a project without one still has a Drive",
  async ({ page, platform }) => {
    test.setTimeout(180_000);
    const api = await platform.setup();
    await signIn(page, platform);
    await page.getByRole("link", { name: "Settings" }).first().click();
    await page
      .getByRole("navigation", { name: "Settings sections" })
      .getByRole("link", { name: "GitHub" })
      .click();
    const github = page.getByRole("region", { name: "GitHub", exact: true });
    await github.getByLabel("GitHub organization that owns the App").fill("acme");
    await github.getByRole("button", { name: "Create the GitHub App" }).click();
    await expect(github.getByRole("status")).toHaveText(
      "The GitHub App was created. Install it on the repositories your teams work on.",
    );
    await github.getByRole("button", { name: "Install on GitHub" }).click();
    await expect(github.getByRole("status")).toHaveText(
      "The installation is connected to this organization.",
    );

    const { items: installations } = await api("/v1/github/installations");
    expect(installations).toMatchObject([{ account_login: "acme" }]);
    const { items: listed } = await api(
      `/v1/github/installations/repositories?installation_id=${installations[0].id}`,
    );
    expect(listed.map((repository) => repository.full_name)).toEqual(["acme/app", "acme/shop"]);
    const shop = listed.find((repository) => repository.full_name === "acme/shop");

    await page.goto(`${platform.origin}/projects`);
    const main = page.getByRole("main");
    await main.getByRole("button", { name: "Add a project", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Add a project", exact: true });
    await dialog.getByLabel("Project name", { exact: true }).fill("Atlas");
    await dialog.getByLabel("Issue key prefix", { exact: true }).fill("GRM");
    await dialog.getByLabel("Default worker pool", { exact: true }).fill("mac-workers");
    await dialog.getByLabel("GitHub account", { exact: true }).selectOption(installations[0].id);
    await dialog
      .getByLabel("Repository", { exact: true })
      .selectOption(String(shop.github_repository_id));
    await dialog.getByRole("button", { name: "Create project", exact: true }).click();
    await dialog.getByRole("button", { name: "Not now", exact: true }).click();
    await dialog.getByRole("button", { name: "Skip", exact: true }).click();
    await expect(dialog).toBeHidden();

    const atlas = (await api("/v1/projects")).items.find((project) => project.name === "Atlas");
    expect(atlas).toMatchObject({ key: "GRM", default_pool: "mac-workers" });
    expect(atlas.repositories).toHaveLength(1);
    const [bound] = atlas.repositories;
    expect(bound).toMatchObject({ provider: "github", default_branch: "main" });
    expect(bound.remote_url).toBe(shop.remote_url);
    expect(bound.github_repository_id).toBe(shop.github_repository_id);

    await page.goto(`${platform.origin}/projects`);
    await main.getByRole("button", { name: "Add a project", exact: true }).click();
    const second = page.getByRole("dialog", { name: "Add a project", exact: true });
    await second.getByLabel("Project name", { exact: true }).fill("Editorial");
    await second.getByLabel("Issue key prefix", { exact: true }).fill("EDIT");
    await second.getByRole("button", { name: "Create project", exact: true }).click();
    await second.getByRole("button", { name: "Not now", exact: true }).click();
    await second.getByRole("button", { name: "Skip", exact: true }).click();
    await expect(second).toBeHidden();
    const editorial = (await api("/v1/projects")).items.find(
      (project) => project.name === "Editorial",
    );
    expect(editorial).toMatchObject({ key: "EDIT", repositories: [] });
    await expect(main.getByText("No repository", { exact: true })).toBeVisible();

    await page.goto(`${platform.origin}/drive/`);
    await page.locator('[data-drive-pick="project"]').filter({ hasText: "Editorial" }).click();
    await expect(page).toHaveURL(new RegExp(`/drive/project/${editorial.id}`));
    await expect(page.locator("[data-drive-empty]")).toBeVisible();
  },
  withGitHub,
);

acceptance(
  "US-09.3",
  "shows a name, gremlin avatar, and role for every agent on both team rosters",
  async ({ page, platform }) => {
    const api = await platform.setup();
    const project = await api("/v1/projects", {
      method: "POST",
      status: 201,
      data: { name: "Atlas", key: "ATL" },
    });
    const teams = [];
    for (const { name, harness, lead, subagents } of [
      {
        name: "Management",
        harness: "claude_code",
        lead: { name: "Morgan", role_description: "Leads project planning." },
        subagents: [{ name: "Scout", role_description: "Researches staffing needs." }],
      },
      {
        name: "Development",
        harness: "oh_my_pi",
        lead: { name: "Pip", role_description: "Leads implementation." },
        subagents: [
          { name: "Rivet", role_description: "Builds features." },
          { name: "Moss", role_description: "Reviews changes." },
        ],
      },
    ]) {
      const { id } = await api("/v1/teams", {
        method: "POST",
        status: 201,
        data: {
          project_id: project.id,
          name,
          harness,
          lead,
          parent_team_id: teams[0]?.id,
        },
      });
      for (const data of subagents) {
        await api(`/v1/teams/${id}/agents`, { method: "POST", status: 201, data });
      }
      teams.push({ id, name, agents: [lead, ...subagents] });
    }
    await page.goto(`${platform.origin}/sign-in`);
    await page.getByLabel("Email").fill(admin.email);
    await page.getByLabel("Password").fill(admin.password);
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    await expect(page).toHaveURL(`${platform.origin}/issues`);

    const main = page.getByRole("main");
    for (const team of teams) {
      await page.goto(`${platform.origin}/teams/${team.id}`);
      await expect(main.getByRole("heading", { name: team.name, exact: true })).toBeVisible();
      await main.getByRole("tab", { name: "Roster", exact: true }).click();
      const roster = main.getByRole("tabpanel", { name: "Roster", exact: true });
      const rows = roster.getByRole("list").getByRole("listitem");
      await expect(rows).toHaveCount(team.agents.length);
      for (const agent of team.agents) {
        const row = rows.filter({ has: page.getByText(agent.name, { exact: true }) });
        await expect(row.getByText(agent.name, { exact: true })).toBeVisible();
        await expect(row.getByText(agent.role_description, { exact: true })).toBeVisible();
        await expect(row.locator('svg[viewBox="-1 0 14 13"]')).toBeVisible();
      }
    }
  },
);

acceptance(
  "US-09.1",
  "hiring the built-in template previews the tree, pool, reporting person, limits, budgets and every default, then creates both teams with their reporting line",
  async ({ page, platform }) => {
    const api = await platform.setup();
    const project = await api("/v1/projects", {
      method: "POST",
      status: 201,
      data: {
        name: "Atlas",
        key: "ATL",
        default_pool: "mac",
        repository: { provider: "git", remote_url: "https://git.example.test/acme/atlas.git" },
      },
    });
    await api("/v1/budgets", {
      method: "POST",
      data: { project_id: project.id, metric: "run_seconds", period: "week", limit: 40 * 3600 },
    });
    const expected = await api("/v1/templates/gremlet/instantiate-preview", {
      method: "POST",
      data: { project_id: project.id },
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

    await expect(hire.getByRole("heading", { name: "Everything this creates" })).toBeVisible();
    await expect(hire.locator('[data-preview-team="Management"]')).toContainText("ATL/management");
    await expect(hire.locator('[data-preview-team="Management"]')).toContainText(
      "Claude Code · in Atlas",
    );
    await expect(hire.locator('[data-preview-team="Development"]')).toContainText(
      "oh-my-pi · in Atlas · 1 at the start · up to 3",
    );
    await expect(hire.locator('[data-preview-version="gremlet"]')).toContainText("version 1");
    await expect(hire.locator('[data-preview-version="development-oh-my-pi"]')).toContainText(
      "version 1",
    );
    await expect(hire.locator('[data-agent="Gaffer"]')).toContainText("Management");
    await expect(hire.locator('[data-agent="Gaffer"]')).toContainText("Claude Code · haiku");
    await expect(hire.locator('[data-agent="Tock"]')).toContainText("Development");
    await expect(hire.locator('[data-agent="Tock"]')).toContainText(
      "oh-my-pi · openai-codex/gpt-6-luna · low",
    );
    await expect(hire.locator('[data-preview-runs="Management"]')).toHaveText(
      `Management · runs in the pool mac, the project's default · reports to ${admin.name} · ${admin.name} pays for its runs`,
    );
    await expect(hire.locator('[data-preview-runs="Development"]')).toHaveText(
      `Development · runs in the pool mac, the project's default · reports to Management · ${admin.name} pays for its runs`,
    );
    await expect(hire.locator('[data-preview-may="Management"]')).toContainText(
      "hires the teams its template lists · repository: No checkout",
    );
    await expect(hire.locator('[data-preview-may="Development"]')).toContainText(
      "does not hire · repository: Write",
    );
    await expect(hire.locator('[data-preview-range="Development"]')).toHaveText(
      "Development under Management: 1 at the start, up to 3",
    );
    await expect(hire.locator('[data-preview-budget="project"]')).toHaveText(
      "Atlas: 40 h of run time a week",
    );
    await expect(hire.locator('[data-preview-budget="own"]')).toBeVisible();
    const defaults = hire.locator("[data-preview-defaults]");
    await expect(defaults.locator("[data-default]")).toHaveCount(expected.defaults.length);
    for (const entry of expected.defaults) {
      const team = expected.teams.find((each) => each.path === entry.path).name;
      await expect(
        defaults.locator(`[data-default="${entry.field}"]`).filter({ hasText: `${team} · ` }),
      ).toHaveCount(1);
    }
    await expect(defaults.locator('[data-default="responsible_member_id"]')).toContainText(
      `Management · Who pays: ${admin.name}`,
    );
    await expect(
      defaults.locator('[data-default="target_pool"]').filter({ hasText: "Development · " }),
    ).toContainText("Where it runs: pool mac");
    await expect(defaults).not.toContainText("mem_");
    await expect(defaults).not.toContainText("responsible_member_id");
    expect((await api(`/v1/teams?project_id=${project.id}`)).items).toHaveLength(0);

    await hire.getByRole("button", { name: "Hire Management", exact: true }).click();
    await expect(hire).toBeHidden();
    const branch = main
      .locator("[data-team-tree] li")
      .filter({ has: page.locator('[data-team-node="Management"]') })
      .last();
    await expect(branch.locator('[data-team-node="Development"]')).toBeVisible();
    const teams = (await api(`/v1/teams?project_id=${project.id}`)).items;
    const management = teams.find((team) => team.name === "Management");
    expect(teams).toHaveLength(2);
    expect(management).toMatchObject({
      harness: "claude_code",
      repo_access: "none",
      parent_team_id: null,
      reports_to_member_id: expected.teams[0].reports_to_member_id,
      template: { template: "gremlet", version: 1 },
    });
    expect(teams.find((team) => team.name === "Development")).toMatchObject({
      harness: "oh_my_pi",
      repo_access: "write",
      parent_team_id: management.id,
      template: { template: "development-oh-my-pi", version: 1, child_key: "development" },
    });

    // ORG-16: the settings a team took from its template version are marked on its own page.
    await page.goto(`${platform.origin}/teams/${management.id}?tab=settings`);
    const origin = page.locator('[data-template-origin="gremlet"]');
    await expect(origin).toContainText("Hired from gremlet v1.");
    await expect(origin.locator('[data-from-template="harness"]')).toContainText("Claude Code");
    await expect(origin.locator('[data-from-template="harness"]')).toContainText(
      "From the template",
    );
    await expect(origin.locator('[data-from-template="repo_access"]')).toContainText("No checkout");
    const managementDefaults = (await api(`/v1/teams/${management.id}`)).settings?.defaults_applied;
    expect(Array.isArray(managementDefaults) && managementDefaults.length > 0).toBe(true);
    await expect(origin).toContainText("The template did not state these");
    for (const entry of managementDefaults) {
      await expect(origin.locator(`[data-default="${entry.field}"]`)).toHaveCount(1);
    }
    const development = teams.find((team) => team.name === "Development");
    await page.goto(`${platform.origin}/teams/${development.id}?tab=settings`);
    const child = page.locator('[data-template-origin="development-oh-my-pi"]');
    await expect(child).toContainText("Hired from development-oh-my-pi v1.");
    await expect(child.locator('[data-from-template="harness"]')).toContainText("oh-my-pi");
    await expect(child.locator('[data-from-template="repo_access"]')).toContainText("Write");
  },
);

// A template file as Export writes it: a docs office over two to four writing teams whose lead
// states no model, effort or tools.
function docsFile({ model, cycle = false, office = "docs-office" } = {}) {
  const lead = { name: "Quill", role_description: "Writes the docs." };
  if (model) Object.assign(lead, { model, effort: "low", tools: ["read", "edit"] });
  const docs = { version: 1, node: { name: "Docs", harness: "codex", lead } };
  if (cycle) {
    docs.node.grants = [{ capability: "staffing" }];
    docs.children = [
      { key: "office", template: office, version: 1, min_standing: 0, max_total: 1 },
    ];
  }
  return {
    format: 1,
    root: { template: office, version: 1 },
    templates: [
      {
        slug: office,
        name: "Docs office",
        versions: [
          {
            version: 1,
            node: {
              name: "Docs office",
              harness: "claude_code",
              repo_access: "read",
              target_pool: "writing",
              grants: [{ capability: "staffing" }],
              lead: { name: "Ink", model: "haiku", effort: "low", tools: ["read"] },
              rules: [
                {
                  key: "tone",
                  description: "How the docs sound",
                  load_mode: "always",
                  body: "Plain words.",
                },
              ],
            },
            children: [
              { key: "writers", template: "docs", version: 1, min_standing: 2, max_total: 4 },
            ],
          },
        ],
      },
      { slug: "docs", name: "Docs", versions: [docs] },
    ],
  };
}

acceptance(
  "US-09.4",
  "importing a template file shows the hire's preview with every default, adds it, and refuses conflicting versions and a cycle without writing anything",
  async ({ page, platform }, testInfo) => {
    const api = await platform.setup();
    const files = {};
    for (const [name, file] of Object.entries({
      docs: docsFile(),
      conflict: docsFile({ model: "gpt-6-luna", office: "another-office" }),
      cycle: docsFile({ cycle: true }),
    })) {
      files[name] = testInfo.outputPath(`${name}.gremlet-template.json`);
      await writeFile(files[name], JSON.stringify(file));
    }
    const expected = await api("/v1/template-imports/preview", {
      method: "POST",
      data: { file: docsFile() },
    });
    await signIn(page, platform);
    await page.goto(`${platform.origin}/settings/templates`);
    const main = page.getByRole("main");
    const dialog = page.getByRole("dialog", { name: "Import a template file", exact: true });
    const open = async () => {
      await main.getByRole("button", { name: "Import a template file", exact: true }).click();
      await expect(dialog).toBeVisible();
    };

    await open();
    await dialog.getByLabel("Template file").setInputFiles(files.docs);
    const preview = dialog.locator("[data-preview]");
    await expect(
      preview.getByRole("heading", { name: "docs.gremlet-template.json" }),
    ).toBeVisible();
    await expect(preview.locator('[data-preview-team="Docs office"]')).toContainText(
      "Claude Code · in the project it is hired into",
    );
    await expect(preview.locator('[data-preview-team="Docs"]')).toContainText(
      "Codex CLI · in its parent's project · 2 at the start · up to 4",
    );
    await expect(preview.locator('[data-preview-version="docs-office"]')).toHaveText(
      "Docs office version 1, new here",
    );
    await expect(preview.locator('[data-preview-version="docs"]')).toHaveText(
      "Docs version 1, new here",
    );
    await expect(preview.locator('[data-agent="Quill"]')).toHaveText(
      "Quill · Docs · Writes the docs. · Codex CLI · model not stated · effort not stated",
    );
    await expect(preview.locator('[data-preview-runs="Docs"]')).toHaveText(
      "Docs · pool not stated: the project's default pool · reports to Docs office · who pays is chosen when you hire",
    );
    await expect(preview.locator('[data-preview-runs="Docs office"]')).toHaveText(
      "Docs office · runs in the pool writing · who it reports to and who pays are chosen when you hire",
    );
    await expect(preview.locator('[data-preview-may="Docs office"]')).toContainText(
      "hires the teams its template lists · repository: Read only",
    );
    await expect(preview.locator('[data-preview-may="Docs"]')).toContainText(
      "does not hire · repository access not stated",
    );
    await expect(preview.locator('[data-preview-range="Docs"]')).toHaveText(
      "Docs under Docs office: 2 at the start, up to 4",
    );
    await expect(preview.locator('[data-preview-budget="own"]')).toBeVisible();
    const defaults = preview.locator("[data-preview-defaults]");
    await expect(defaults.locator("[data-default]")).toHaveCount(expected.defaults.length);
    for (const entry of expected.defaults) {
      const team = expected.tree.find((node) => node.path === entry.path).name;
      await expect(
        defaults.locator(`[data-default="${entry.field}"]`).filter({ hasText: `${team} · ` }),
      ).toHaveCount(1);
    }
    await expect(defaults.locator('[data-default="lead.model"]')).toHaveText(
      /^Docs · Model of the lead: the harness's own/,
    );
    expect((await api("/v1/templates")).items.map((template) => template.slug)).not.toContain(
      "docs-office",
    );

    const teams = await api("/v1/teams");
    await dialog.getByRole("button", { name: "Add 2 templates", exact: true }).click();
    await expect(dialog.locator("[data-import-result]")).toContainText("Added");
    await expect(dialog.locator("[data-import-result]")).toContainText("Docs office version 1");
    expect(await api("/v1/templates/docs")).toMatchObject({
      source: "imported",
      current_version: 1,
    });
    expect(await api("/v1/templates/docs-office")).toMatchObject({
      source: "imported",
      current_version: 1,
    });
    expect(await api("/v1/teams")).toEqual(teams);
    await dialog.getByRole("button", { name: "Close", exact: true }).click();
    await expect(dialog).toBeHidden();
    const stored = await api("/v1/templates?include_archived=true");
    const docs = await api("/v1/templates/docs");

    await open();
    await dialog.getByLabel("Template file").setInputFiles(files.conflict);
    const refusal = dialog.locator("[data-import-conflicts]");
    await expect(refusal).toContainText("This file cannot be imported");
    await expect(refusal).toContainText(
      "Docs 1: this organization already has this version with different content",
    );
    await expect(refusal).toContainText("Fix the file where it was exported and import it again.");
    await expect(dialog.locator('[data-preview-version="another-office"]')).toHaveText(
      "Docs office version 1, new here",
    );
    await expect(
      dialog.getByRole("button", { name: "Add 1 template", exact: true }),
    ).toBeDisabled();

    await dialog.getByLabel("Template file").setInputFiles(files.cycle);
    await expect(dialog.getByRole("alert")).toContainText(
      "Docs-office version 1 contains itself through docs version 1: a template tree has no cycles.",
    );
    await expect(dialog.getByRole("alert")).toContainText("Nothing was added.");
    await expect(dialog.locator("[data-preview]")).toHaveCount(0);
    await expect(dialog.getByRole("button", { name: /^Add / })).toHaveCount(0);
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(dialog).toBeHidden();

    expect(await api("/v1/templates?include_archived=true")).toEqual(stored);
    expect(await api("/v1/templates/docs")).toEqual(docs);
    expect((await api("/v1/templates/docs")).version.node.lead.model ?? null).toBeNull();
  },
);

acceptance(
  "US-14.4",
  "returns the first comment marked as a duplicate for a repeated client key",
  async ({ platform }) => {
    const api = await platform.setup();
    const issue = await api("/v1/issues", {
      method: "POST",
      status: 201,
      data: { title: "Comment twice" },
    });
    const send = () =>
      api(`/v1/issues/${issue.id}/comments`, {
        method: "POST",
        status: 201,
        data: { body: "Please cover the retry limit.", client_key: "client-key-0001" },
      });
    const first = await send();
    const second = await send();
    expect(first.duplicate).toBe(false);
    expect(second.duplicate).toBe(true);
    expect(second.comment.id).toBe(first.comment.id);
    const { items } = await api(`/v1/issues/${issue.id}/comments`);
    expect(items.map(({ body }) => body)).toEqual(["Please cover the retry limit."]);
  },
);

acceptance(
  "US-12.3",
  "runs an issue with one team at a time, and a reassigned issue only with its new team",
  async ({ platform }) => {
    const api = await platform.setup();
    const create = (path, data) => api(path, { method: "POST", status: 201, data });
    const shop = await create("/v1/projects", { name: "Shop", key: "SHOP" });
    const team = (name) =>
      create("/v1/teams", { project_id: shop.id, name, harness: "codex", lead: { name } });
    const design = await team("Design");
    const build = await team("Build");
    const issue = await create("/v1/issues", { title: "Checkout", assignee_team_id: design.id });
    const runs = async () =>
      (await api(`/v1/runs?issue=${issue.id}`)).items.map(({ team_id, state, outcome }) => [
        team_id,
        state,
        outcome,
      ]);
    await expect.poll(runs).toEqual([[design.id, "queued", null]]);

    await api(`/v1/issues/${issue.id}/assign`, { method: "POST", data: { team_id: build.id } });
    await expect.poll(runs).toEqual([
      [build.id, "queued", null],
      [design.id, "ended", "stopped"],
    ]);
    const { state, active_run } = await api(`/v1/teams/${design.id}/queue`);
    expect(state).toBe("idle");
    expect(active_run).toBeNull();
  },
);

test("smoke/attachment-size stores a multi-megabyte file on a comment and serves it back", async ({
  platform,
}) => {
  const api = await platform.setup();
  const issue = await api("/v1/issues", { method: "POST", status: 201, data: { title: "Attach" } });
  const { comment } = await api(`/v1/issues/${issue.id}/comments`, {
    method: "POST",
    status: 201,
    data: { body: "See the file." },
  });
  const content = Buffer.alloc(3 * 1024 * 1024, 7);
  const attachment = await api(`/v1/issues/${issue.id}/attachments`, {
    method: "POST",
    status: 201,
    data: {
      comment_id: comment.id,
      filename: "big.bin",
      media_type: "application/octet-stream",
      content_base64: content.toString("base64"),
    },
  });
  expect(attachment).toMatchObject({ comment_id: comment.id, size: content.length });
  const read = await api(`/v1/attachments/${attachment.id}`);
  expect(Buffer.from(read.content_base64, "base64").equals(content)).toBe(true);
});

test("smoke/sign-in signs in and shows a seeded issue", async ({ page, platform }) => {
  const api = await platform.setup();
  const issue = await api("/v1/issues", {
    method: "POST",
    status: 201,
    data: { title: "Acceptance fixture issue" },
  });
  await page.goto(`${platform.origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill("wrong-password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("alert")).toHaveText("The email or password is incorrect.");
  await page.getByLabel("Password").fill(admin.password);
  await page.getByRole("button", { name: "Sign in" }).click();
  const table = page.getByRole("table", { name: "Organization issues" });
  await expect(table.getByRole("cell", { name: issue.key })).toBeVisible();
  await expect(table.getByRole("cell", { name: "Acceptance fixture issue" })).toBeVisible();
});

acceptance(
  "US-21.3",
  "filters issue lists by project, team, member and status type",
  async ({ page, platform }) => {
    const api = await platform.setup();
    const {
      organizations: [{ member_id: memberId }],
    } = await api("/v1/session");
    const create = (path, data) => api(path, { method: "POST", status: 201, data });
    const atlas = await create("/v1/projects", { name: "Atlas", key: "ATL" });
    const editorial = await create("/v1/projects", { name: "Editorial", key: "EDIT" });
    const core = await create("/v1/teams", {
      project_id: atlas.id,
      name: "Core team",
      harness: "oh_my_pi",
      lead: { name: "Morgan" },
    });
    const statuses = [
      ["backlog", "Backlog", "open"],
      ["todo", "To do", "open"],
      ["in_progress", "In progress", "open"],
      ["in_review", "In review", "open"],
      ["needs_you", "Needs you", "open"],
      ["blocked", "Blocked", "open"],
      ["done", "Done", "closed"],
      ["canceled", "Canceled", "closed"],
    ];
    const issues = [];
    for (const [status, label, type] of statuses) {
      const issue = await create("/v1/issues", {
        project_id: atlas.id,
        title: `${label} fixture issue`,
        status,
        ...(status === "todo" ? { assignee_member_id: memberId } : { assignee_team_id: core.id }),
      });
      issues.push({ ...issue, label, type });
    }
    const other = await create("/v1/issues", {
      project_id: editorial.id,
      title: "Edit the launch notes",
    });

    await page.goto(`${platform.origin}/sign-in`);
    await page.getByLabel("Email").fill(admin.email);
    await page.getByLabel("Password", { exact: true }).fill(admin.password);
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    const main = page.getByRole("main");
    const table = main.getByRole("table", { name: "Organization issues" });
    const row = (issue) => table.getByRole("row").filter({ hasText: issue.title });
    for (const issue of issues) {
      await expect(row(issue)).toBeVisible();
      await expect(
        table.getByRole("row", { name: new RegExp(`^${issue.label}.*\\b${issue.type}\\b`, "i") }),
      ).toBeVisible();
    }
    await expect(row(other)).toBeVisible();
    const issueLinks = table.getByRole("link");
    await issueLinks.first().focus();
    await page.keyboard.press("j");
    await expect(issueLinks.nth(1)).toBeFocused();
    await page.keyboard.press("k");
    await expect(issueLinks.first()).toBeFocused();
    const group = (name) => main.getByRole("radiogroup", { name, exact: true });
    const chip = (name, option) => group(name).getByRole("radio", { name: option, exact: true });
    const tap = (name, option) => group(name).getByText(option, { exact: true }).click();
    await tap("Project", atlas.name);
    await expect(chip("Project", atlas.name)).toBeChecked();
    await expect(row(other)).toHaveCount(0);
    await tap("Team", core.name);
    await expect(row(issues[1])).toHaveCount(0);
    await expect(row(issues[0])).toBeVisible();
    await tap("Team", "All teams");
    await main.getByText("Advanced filters", { exact: true }).click();
    const apply = main.getByRole("button", { name: "Apply filters", exact: true });
    await main.getByRole("combobox", { name: "Assigned member", exact: true }).selectOption("me");
    await apply.click();
    await expect(row(issues[1])).toBeVisible();
    await expect(row(issues[0])).toHaveCount(0);
    await main.getByRole("combobox", { name: "Assigned member", exact: true }).selectOption("");
    await main.getByRole("combobox", { name: "Status type", exact: true }).selectOption("closed");
    await apply.click();
    await expect(row(issues[6])).toBeVisible();
    await expect(row(issues[7])).toBeVisible();
    await expect(row(issues[0])).toHaveCount(0);
  },
);

acceptance(
  "US-05.3",
  "pairs a worker, keeps it connected across a platform restart, and removes it from the browser, all without a restart",
  async ({ page, platform }) => {
    const api = await platform.setup();
    const worker = platform.worker("paired");
    const pairing = worker.pair();
    await expect
      .poll(() => pairing.stdout.includes("Pairing code:"), {
        message: "Worker did not offer a code",
      })
      .toBe(true);
    const code = pairing.stdout.match(/Pairing code: (\S+)/)[1];
    const { id, hostname, owner_member_id } = await api("/v1/worker-pairings/confirm", {
      method: "POST",
      status: 201,
      data: { code },
    });
    expect(owner_member_id).toBeTruthy();
    await expect.poll(() => pairing.status).toBe(0);
    let daemon = worker.run();
    const connection = async () => (await worker.cli("status")).match(/connected \(([^)]+)\)/)?.[1];
    const status = async () => (await api("/v1/workers")).items.find((worker) => worker.id === id);
    await expect.poll(async () => (await status())?.status).toBe("online");
    await expect.poll(connection).toBeTruthy();
    await page.goto(`${platform.origin}/sign-in`);
    await page.getByLabel("Email").fill(admin.email);
    await page.getByLabel("Password", { exact: true }).fill(admin.password);
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    await expect(page).toHaveURL(`${platform.origin}/issues`);
    await page.goto(`${platform.origin}/workers/${id}`);
    const details = page.getByRole("main");
    await expect(details.getByRole("heading", { name: hostname, exact: true })).toBeVisible();
    await expect(details.getByText("Your personal worker", { exact: true })).toBeVisible();
    await expect(details.getByText("Online", { exact: true })).toBeVisible();

    const beforeRestart = await connection();
    await platform.restart();
    await expect
      .poll(async () => {
        const after = await connection();
        return Boolean(after && after !== beforeRestart);
      })
      .toBe(true);
    await expect.poll(async () => (await status())?.status).toBe("online");
    await page.reload();
    await expect(details.getByText("Online", { exact: true })).toBeVisible();

    expect(await worker.cli("pause")).toMatch(/Availability:\s+paused/);
    await expect.poll(async () => (await status())?.availability).toBe("paused");
    expect(await worker.cli("resume")).toMatch(/Availability:\s+accepting/);
    await expect.poll(async () => (await status())?.availability).toBe("accepting");
    await worker.cli("drain");
    await expect.poll(() => daemon.status).toBe(0);
    await expect.poll(async () => (await status())?.status).toBe("offline");
    daemon = worker.run();
    await expect.poll(connection).toBeTruthy();

    const second = platform.worker("added");
    const added = second.pair();
    await expect.poll(() => added.stdout.includes("Pairing code:")).toBe(true);
    const { id: addedId } = await api("/v1/worker-pairings/confirm", {
      method: "POST",
      status: 201,
      data: { code: added.stdout.match(/Pairing code: (\S+)/)[1] },
    });
    await expect.poll(() => added.status).toBe(0);
    const addedDaemon = second.run();
    await expect
      .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === addedId)?.status)
      .toBe("online");

    await page.reload();
    await expect(details.getByText("Online", { exact: true })).toBeVisible();
    await details.getByRole("button", { name: "Remove worker", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: `Remove ${hostname}` });
    await expect(dialog).toContainText("pair it again");
    await dialog.getByRole("button", { name: "Remove worker", exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(details.getByText("Revoked", { exact: true })).toBeVisible();
    await expect(details.getByRole("button", { name: "Remove worker", exact: true })).toHaveCount(
      0,
    );
    await expect.poll(() => daemon.status).toBeDefined();
    expect((await status())?.revoked_at).toBeTruthy();
    expect(
      (await api("/v1/workers")).items.find((w) => w.id === addedId)?.status,
      "removing one worker leaves the others connected",
    ).toBe("online");
    await second.cli("stop");
    await expect.poll(() => addedDaemon.status).toBe(0);
  },
);

test("smoke/US-07 signs a worker in through the sign-in terminal, stops using it on sign-out, and forbids unofficial clients", async ({
  platform,
  stub,
}) => {
  const api = await platform.setup();
  const worker = platform.worker("accounts");
  const pairing = worker.pair();
  await expect.poll(() => pairing.stdout.includes("Pairing code:")).toBe(true);
  const code = pairing.stdout.match(/Pairing code: (\S+)/)[1];
  const { id: workerId } = await api("/v1/worker-pairings/confirm", {
    method: "POST",
    status: 201,
    data: { code },
  });
  await expect.poll(() => pairing.status).toBe(0);
  worker.run("--stub-harness", stub.program, "--stub-script", stub.script);
  const online = async () => (await api("/v1/workers")).items.find((w) => w.id === workerId);
  await expect.poll(async () => (await online())?.status).toBe("online");

  await api("/v1/workers/logins/sign-in", {
    method: "POST",
    status: 404,
    data: { worker_id: workerId, harness: "claude_code" },
  });
  const claude = await acknowledge(api, workerId, "claude_code");
  expect(claude.notice.kind).toBe("terms");
  expect(claude.login.blocked ?? null).toBeNull();
  const { end, seen } = await signInOnWorker(platform, api, workerId, "claude_code");
  expect(end).toEqual({ closed: true, exit_code: 0 });
  expect(seen).toContain("Signed in as");
  await expect
    .poll(async () => (await login(api, workerId, "claude_code"))?.state)
    .toBe("signed_in");

  const pi = await acknowledge(api, workerId, "oh_my_pi", "anthropic");
  expect(pi.notice).toMatchObject({ kind: "risk", confirmation: expect.any(String) });
  await api("/v1/organization/settings", {
    method: "POST",
    data: { unofficial_client_logins: "forbidden" },
  });
  expect((await login(api, workerId, "oh_my_pi")).blocked).toBe("unofficial_client_forbidden");
  expect((await login(api, workerId, "claude_code")).blocked ?? null).toBeNull();
  const unnamed = await api("/v1/workers/logins/sign-in", {
    method: "POST",
    status: 400,
    data: { worker_id: workerId, harness: "oh_my_pi" },
  });
  expect(JSON.stringify(unnamed)).toContain("oh_my_pi needs a provider");
  await api("/v1/workers/logins/sign-in", {
    method: "POST",
    status: 403,
    data: { worker_id: workerId, harness: "oh_my_pi", provider: "anthropic" },
  });

  const signedOut = await api("/v1/workers/logins/sign-out", {
    method: "POST",
    data: { worker_id: workerId, harness: "claude_code" },
  });
  expect(signedOut.login.id).toBe(claude.login.id);
  expect(signedOut.left_on_worker).toBe(
    "Gremlet stops using this login; it stays on the machine and usable outside Gremlet.",
  );
  expect(await login(api, workerId, "claude_code")).toMatchObject({
    id: claude.login.id,
    acknowledged: false,
    state: "signed_in",
    blocked: "needs_acknowledgement",
  });
});

acceptance(
  "US-06.2",
  "sends a project's issues to the workers of its default pool",
  async ({ platform, stub }) => {
    const api = await platform.setup();
    test.skip(
      process.platform !== "linux",
      "a shared worker runs attempts in containers, which need Linux with Docker",
    );
    const elsewhere = await stubWorker(platform, api, "elsewhere", "mac", stub, { shared: true });
    const pooled = await stubWorker(platform, api, "pooled", "linux", stub, { shared: true });
    const issue = await stubRun(api, { pool: "linux", title: "Build it" });
    const workers = async () =>
      (await api(`/v1/issues/${issue.id}/session`)).runs.flatMap((run) =>
        run.attempts.map((attempt) => attempt.worker_id),
      );
    await expect.poll(workers, { timeout: 30_000 }).toContain(pooled);
    expect(await workers()).not.toContain(elsewhere);
  },
);

acceptance(
  "US-07.4",
  "does not use oh-my-pi subscription accounts for new runs once unofficial clients are forbidden",
  async ({ platform, stub }) => {
    const api = await platform.setup();
    const create = (path, data) => api(path, { method: "POST", status: 201, data });
    const workerId = await stubWorker(platform, api, "pi", "linux", stub);
    await acknowledge(api, workerId, "oh_my_pi", "anthropic");
    const { end } = await signInOnWorker(platform, api, workerId, "oh_my_pi", "anthropic");
    expect(end).toEqual({ closed: true, exit_code: 0 });
    await expect
      .poll(async () => (await login(api, workerId, "oh_my_pi"))?.state)
      .toBe("signed_in");
    await api("/v1/organization/settings", {
      method: "POST",
      data: { unofficial_client_logins: "forbidden" },
    });

    const project = await create("/v1/projects", { name: "Pi", key: "PI", default_pool: "linux" });
    const team = await create("/v1/teams", {
      project_id: project.id,
      name: "Pi team",
      harness: "oh_my_pi",
      lead: { name: "Lead" },
    });
    const issue = await create("/v1/issues", {
      project_id: project.id,
      title: "Use the forbidden account",
      assignee_team_id: team.id,
    });
    const run = async () => (await api(`/v1/runs?issue=${issue.id}`)).items[0];
    await expect
      .poll(async () => (await run())?.blocked_reason, { timeout: 30_000 })
      .toBe("account_missing");
    expect((await run()).state).toBe("queued");
    expect((await api(`/v1/issues/${issue.id}/session`)).runs.flatMap((r) => r.attempts)).toEqual(
      [],
    );
  },
);

// A shared stub worker in pool "linux" whose lead, on an issue titled "hit the limit", reaches
// its login's limit with the window resetting at `resetsAt`, comes back when woken at the reset,
// and does any other work.
async function limitWorker(platform, api, stub, scratch, name, resetsAt) {
  const script = resolve(scratch, `${name}-script.json`);
  await writeFile(
    script,
    JSON.stringify({
      lead: [
        {
          when: "hit the limit",
          steps: [
            { do: "limit", resets_at: resetsAt.toISOString() },
            { do: "say", text: "done after the limit" },
          ],
        },
        { when: "other work", steps: [{ do: "say", text: "other work done" }] },
        { when: "limit window resets", steps: [{ do: "say", text: "back after the reset" }] },
      ],
      subagents: [],
    }),
  );
  return stubWorker(platform, api, name, "linux", stub, { script });
}

// The worker's codex login, acknowledged and signed in through the sign-in terminal.
async function codexLogin(platform, api, workerId) {
  await acknowledge(api, workerId, "codex");
  const { end } = await signInOnWorker(platform, api, workerId, "codex");
  expect(end).toEqual({ closed: true, exit_code: 0 });
  await expect.poll(async () => (await login(api, workerId, "codex"))?.state).toBe("signed_in");
  return login(api, workerId, "codex");
}

// A codex team in a new project of pool "linux", and a function that files an issue for it.
async function codexTeam(api) {
  const create = (path, data) => api(path, { method: "POST", status: 201, data });
  const project = await create("/v1/projects", {
    name: "Core",
    key: "CORE",
    default_pool: "linux",
  });
  const team = await create("/v1/teams", {
    project_id: project.id,
    name: "Builders",
    harness: "codex",
    lead: { name: "Lead" },
  });
  return (title) =>
    create("/v1/issues", { project_id: project.id, title, assignee_team_id: team.id });
}

// What a person sees of an issue's runs: each run's state and each attempt's worker, session,
// the login or key it used and how it ended; the issue's open waits; and its notices and
// messages.
async function limitView(api, issueId) {
  const session = await api("/v1/issues/" + issueId + "/session");
  const events = (await api("/v1/issues/" + issueId + "/transcript?limit=200")).items;
  const waits = (await api("/v1/issues/" + issueId + "/waits")).items;
  return {
    queued: (await api("/v1/runs?issue=" + issueId)).items.filter((r) => r.state === "queued"),
    attempts: session.runs.flatMap((r) =>
      r.attempts.map((attempt) => ({
        worker: attempt.worker_id,
        session: attempt.session_id,
        login: attempt.account_id,
        key: attempt.organization_key_id,
        end: attempt.end_reason,
      })),
    ),
    waits: waits.map(({ kind, due_at }) => ({ kind, due_at })),
    notices: events.filter((e) => e.kind === "notice").map((e) => e.payload),
    said: events.filter((e) => e.kind === "message").map((e) => e.payload.text),
  };
}

acceptance(
  "US-23.2",
  "leaves no run of an issue limited on a worker's login to move to another login or the key",
  async ({ platform, stub, scratch }) => {
    const api = await platform.setup();
    const resetsAt = new Date(Date.now() + 60 * 60_000);
    const workers = [
      await limitWorker(platform, api, stub, scratch, "limits-a", resetsAt),
      await limitWorker(platform, api, stub, scratch, "limits-b", resetsAt),
    ];
    const logins = [];
    for (const workerId of workers) logins.push(await codexLogin(platform, api, workerId));
    await api("/v1/organization/keys", {
      method: "POST",
      data: { harness: "codex", api_key: "e2e-not-a-real-key" },
    });
    const issue = await codexTeam(api);

    const limited = await issue("hit the limit");
    const notice = async () =>
      (await limitView(api, limited.id)).notices.find((n) => n.code === "account_limited");
    await expect.poll(notice, { timeout: 30_000 }).toBeTruthy();
    const view = await limitView(api, limited.id);
    expect(view.attempts).toHaveLength(1);
    const [first] = view.attempts;
    expect(first).toMatchObject({ end: "limit", key: null });
    expect(logins.find((l) => l.id === first.login)?.worker_id).toBe(first.worker);
    expect((await notice()).account_id).toBe(first.login);
    expect(Math.abs(Date.parse((await notice()).limited_until) - resetsAt.getTime())).toBeLessThan(
      1000,
    );
    expect(view.queued).toEqual([]);
    expect(view.waits).toEqual([{ kind: "timer", due_at: expect.any(String) }]);
    expect(Math.abs(Date.parse(view.waits[0].due_at) - resetsAt.getTime())).toBeLessThan(1000);
    const [window] = (await login(api, first.worker, "codex")).limits;
    expect(window).toMatchObject({ window: "turn", source: "limit_error" });

    const other = await issue("other work");
    await expect
      .poll(async () => (await limitView(api, other.id)).said, { timeout: 30_000 })
      .toContain("other work done");
    const [elsewhere] = (await limitView(api, other.id)).attempts;
    expect(elsewhere.worker).not.toBe(first.worker);
    expect(elsewhere).toMatchObject({ key: null });
    const after = await limitView(api, limited.id);
    expect(after.attempts).toEqual([first]);
    expect(after.queued).toEqual([]);
  },
);

acceptance(
  "US-23.1",
  "waits out a limited login, takes other work meanwhile, and continues the session at the reset",
  async ({ platform, stub, scratch }) => {
    test.setTimeout(150_000);
    const api = await platform.setup();
    const resetsAt = new Date(Date.now() + 20_000);
    const workerId = await limitWorker(platform, api, stub, scratch, "limits", resetsAt);
    const plan = await codexLogin(platform, api, workerId);
    const issue = await codexTeam(api);

    const waiting = await issue("hit the limit");
    await expect
      .poll(async () => (await limitView(api, waiting.id)).notices.map((n) => n.code), {
        timeout: 30_000,
      })
      .toContain("account_limited");
    expect((await limitView(api, waiting.id)).waits).toEqual([
      { kind: "timer", due_at: expect.any(String) },
    ]);
    const other = await issue("other work");
    await expect
      .poll(async () => (await limitView(api, other.id)).waits, { timeout: 30_000 })
      .toEqual([{ kind: "timer", due_at: expect.any(String) }]);
    const held = await limitView(api, other.id);
    expect(held.queued).toEqual([]);
    expect(held.attempts).toEqual([]);
    expect(held.notices.map((n) => n.code)).toContain("account_limited");
    await expect
      .poll(async () => (await limitView(api, other.id)).said, { timeout: 60_000 })
      .toContain("other work done");
    await expect
      .poll(async () => (await limitView(api, waiting.id)).attempts.length, { timeout: 60_000 })
      .toBeGreaterThan(1);
    await expect
      .poll(async () => (await limitView(api, waiting.id)).said, { timeout: 30_000 })
      .toContain("back after the reset");
    const { attempts } = await limitView(api, waiting.id);
    expect(attempts[0]).toMatchObject({ end: "limit" });
    for (const attempt of attempts) {
      expect(attempt).toMatchObject({ login: plan.id, key: null, session: attempts[0].session });
    }
  },
);

test("smoke/US-26.2 keeps a run and its events through a platform restart mid-run", async ({
  platform,
  stub,
  scratch,
}) => {
  const api = await platform.setup();
  const script = resolve(scratch, "slow-script.json");
  await writeFile(
    script,
    JSON.stringify({
      lead: [
        {
          when: "slow",
          steps: [
            { do: "say", text: "one" },
            { do: "tool", name: "shell", input: { command: "sleep 4" } },
            { do: "say", text: "two" },
            { do: "tool", name: "shell", input: { command: "sleep 0.3" } },
            { do: "say", text: "three" },
          ],
        },
      ],
      subagents: [],
    }),
  );
  await stubWorker(platform, api, "steady", "linux", stub, { script });
  const issue = await stubRun(api, { pool: "linux", title: "slow and steady" });
  const transcript = async () => (await api(`/v1/issues/${issue.id}/transcript?limit=200`)).items;
  const said = async () =>
    (await transcript()).filter((e) => e.kind === "message").map((e) => e.payload.text);
  await expect.poll(said, { timeout: 30_000 }).toContain("one");

  await platform.restart();
  await expect
    .poll(async () => (await api(`/v1/runs?issue=${issue.id}`)).items[0].state, {
      timeout: 30_000,
    })
    .toBe("ended");
  expect(await said()).toEqual(["one", "two", "three"]);
  const seqs = (await transcript()).map((e) => e.seq);
  expect(seqs).toEqual(seqs.map((_, i) => seqs[0] + i));
});

const seenTimes = () => {
  window.__seen = {};
  const marks = ["alpha-mark", "bravo-mark", "charlie-mark", "delta-mark"];
  new MutationObserver(() => {
    const now = Date.now();
    const text = document.querySelector('[role="log"]')?.textContent ?? "";
    for (const mark of marks)
      if (!window.__seen[mark] && text.includes(mark)) window.__seen[mark] = now;
    const running = document.querySelectorAll('[data-step-status="running"]').length;
    const done = document.querySelectorAll('[data-step-status="ok"]').length;
    if (running && !window.__seen[`call${running + done}`])
      window.__seen[`call${running + done}`] = now;
    if (done && !window.__seen[`result${done}`]) window.__seen[`result${done}`] = now;
  }).observe(document, { subtree: true, childList: true, characterData: true });
};

async function watchIssue(browser, platform, issue, credentials) {
  const context = await browser.newContext();
  await context.addInitScript(seenTimes);
  const page = await context.newPage();
  await signIn(page, platform, credentials);
  await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
  return { context, page, log: page.getByRole("log", { name: "Conversation" }) };
}

acceptance(
  "US-13.1",
  "shows agent text, tool calls and results to every watching client within 500 ms and resumes from its cursor without gaps or duplicates",
  async ({ browser, platform, stub, scratch }) => {
    test.setTimeout(150_000);
    const api = await platform.setup();
    const { project, team } = await startRunWorker({ platform, api, stub, scratch }, [
      {
        when: "Stream check",
        steps: [
          { do: "say", text: "alpha-mark" },
          { do: "tool", name: "shell", input: { command: "sleep 2" } },
          { do: "say", text: "bravo-mark" },
          { do: "tool", name: "shell", input: { command: "sleep 12" } },
          { do: "say", text: "charlie-mark" },
          { do: "tool", name: "shell", input: { command: "sleep 2" } },
          { do: "say", text: "delta-mark" },
        ],
      },
    ]);
    const issue = await createIssue(api, { title: "Hold", project_id: project.id });
    const views = [
      await watchIssue(browser, platform, issue),
      await watchIssue(browser, platform, issue),
    ];
    for (const { page } of views) {
      await expect(page.getByText("No team is assigned to this issue.")).toBeVisible();
    }
    await api(`/v1/issues/${issue.id}/update`, { method: "POST", data: { title: "Stream check" } });
    await api(`/v1/issues/${issue.id}/assign`, { method: "POST", data: { team_id: team.id } });
    for (const { log } of views) {
      await expect(log.getByText("alpha-mark", { exact: true })).toBeVisible({ timeout: 30_000 });
    }

    // The check is armed before the restart, because the banner is up only while the client
    // has no stream: a restart that takes a while over a loaded runner can reconnect both views
    // before it resolves, and the banner would then be gone before the first look for it.
    const reconnecting = views.map(({ page }) =>
      expect(page.getByText(/^Reconnecting\./)).toBeVisible({ timeout: 60_000 }),
    );
    await platform.restart();
    await Promise.all(reconnecting);
    for (const { page } of views) {
      await expect(page.getByText(/^Reconnecting\./)).toHaveCount(0, { timeout: 20_000 });
    }
    await expect
      .poll(async () => (await runs(api, issue))[0]?.outcome, { timeout: 40_000 })
      .toBe("finished");
    for (const { log } of views) {
      for (const mark of ["alpha-mark", "bravo-mark", "charlie-mark", "delta-mark"]) {
        await expect(log.getByText(mark, { exact: true })).toHaveCount(1);
      }
      await expect(log.getByText(/^Worked for .+ · 1 step$/)).toHaveCount(3);
      await expect(log.getByText("Run 1", { exact: true })).toHaveCount(1);
    }

    const { items } = await api(`/v1/issues/${issue.id}/transcript`);
    const at = (kind, index, text) =>
      Date.parse(
        items.filter((e) => e.kind === kind && (!text || e.payload.text === text))[index]
          .occurred_at,
      );
    for (const { page, context } of views) {
      const seen = await page.evaluate(() => window.__seen);
      const delays = {
        charlie: seen["charlie-mark"] - at("message", 0, "charlie-mark"),
        delta: seen["delta-mark"] - at("message", 0, "delta-mark"),
        call: seen.call3 - at("tool.call", 2),
        result: seen.result3 - at("tool.result", 2),
      };
      for (const [what, delay] of Object.entries(delays)) {
        expect(
          delay,
          `${what} reached the client ${delay} ms after the harness emitted it`,
        ).toBeLessThan(500);
      }
      await context.close();
    }
  },
);

acceptance(
  "US-13.2",
  "lets a run finish with every client closed and shows its result when a client returns",
  async ({ browser, platform, stub, scratch }) => {
    test.setTimeout(120_000);
    const api = await platform.setup();
    const { team } = await startRunWorker({ platform, api, stub, scratch }, [
      {
        when: "Closed check",
        steps: [
          { do: "say", text: "first-mark" },
          { do: "tool", name: "shell", input: { command: "sleep 4" } },
          { do: "say", text: "closed-final-mark" },
        ],
      },
    ]);
    const issue = await createIssue(api, { title: "Closed check", assignee_team_id: team.id });
    const first = await watchIssue(browser, platform, issue);
    await expect(first.log.getByText("first-mark", { exact: true })).toBeVisible({
      timeout: 30_000,
    });
    await expect(first.log.getByText("closed-final-mark", { exact: true })).toHaveCount(0);
    await first.context.close();

    await expect
      .poll(async () => (await runs(api, issue))[0]?.outcome, { timeout: 30_000 })
      .toBe("finished");
    const returning = await watchIssue(browser, platform, issue);
    await expect(returning.log.getByText("closed-final-mark", { exact: true })).toBeVisible();
    await expect(returning.log.getByText("Finished", { exact: true })).toBeVisible();
    await expect(returning.page.getByText("Nothing is running on this issue.")).toBeVisible();
    await returning.context.close();
  },
);

acceptance(
  "US-13.4",
  "shows a change made in one client in every other within one second",
  async ({ browser, platform }) => {
    const api = await platform.setup();
    const organization = await api("/v1/organization");
    const member = await platform.addMember(organization.id);
    const issue = await createIssue(api, { title: "Shared view" });
    const owner = await watchIssue(browser, platform, issue);
    const other = await watchIssue(browser, platform, issue, member);
    for (const view of [owner, other]) {
      await expect(view.page.getByText("No team is assigned to this issue.")).toBeVisible();
    }

    const send = async (from, to, text) => {
      await from.page.getByRole("textbox", { name: "Message" }).fill(text);
      const started = Date.now();
      await from.page.getByRole("button", { name: "Send", exact: true }).click();
      await expect(to.log.getByText(text, { exact: true })).toBeVisible({ timeout: 1_000 });
      return Date.now() - started;
    };
    expect(await send(owner, other, "owner-change-mark")).toBeLessThan(1_000);
    expect(await send(other, owner, "member-change-mark")).toBeLessThan(1_000);
    const memberLabel = "Acceptance Member";
    await expect(owner.log.getByRole("article", { name: memberLabel })).toContainText(
      "member-change-mark",
    );
    await expect(other.log.getByRole("article", { name: "You" }).last()).toContainText(
      "member-change-mark",
    );
    await owner.context.close();
    await other.context.close();
  },
);

acceptance(
  "US-14.2",
  "opens a new issue from a free team's chat and steers the working team's current issue",
  async ({ page, platform, stub, scratch }) => {
    test.setTimeout(120_000);
    const api = await platform.setup();
    const { team } = await startRunWorker({ platform, api, stub, scratch }, [
      {
        when: "Chat check",
        steps: [
          { do: "say", text: "chat-start-mark" },
          { do: "tool", name: "shell", input: { command: "sleep 10" } },
          { do: "say", text: "chat-done {{steers}}" },
        ],
      },
      { when: "", steps: [{ do: "say", text: "fallback-mark" }] },
    ]);
    await signIn(page, platform);
    await page.goto(`${platform.origin}/teams/${team.id}`);
    const main = page.getByRole("main");
    await expect(main.getByRole("tab", { name: "Chat", exact: true })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await expect(main.getByText("Rivet has nothing on its desk")).toBeVisible();
    await main
      .getByPlaceholder("Give Core team something to do")
      .fill("Chat check: tidy the webhook retries\nKeep it small.");
    const sending = page.waitForRequest(
      (request) => request.method() === "POST" && new URL(request.url()).pathname === "/v1/issues",
    );
    await main.getByRole("button", { name: "New issue", exact: true }).last().click();
    await expect(page).toHaveURL(`${platform.origin}/issues?issue=SHOP-1`);
    // The same send again, as the page repeats it when the answer is lost on its way back: the
    // first issue comes back marked as a duplicate, and nothing is created (API-4).
    const send = (await sending).postDataJSON();
    expect(send.client_key).toEqual(expect.any(String));
    expect(await api("/v1/issues", { method: "POST", status: 201, data: send })).toMatchObject({
      key: "SHOP-1",
      duplicate: true,
    });
    const log = page.getByRole("log", { name: "Conversation" });
    await expect(
      page.getByRole("heading", { name: "Chat check: tidy the webhook retries" }),
    ).toBeVisible();
    await expect(log.getByText("chat-start-mark", { exact: true })).toBeVisible({
      timeout: 30_000,
    });
    const sent = (await api(`/v1/issues?assignee_team_id=${team.id}`)).items;
    expect(sent, "the repeated send opened no second issue").toHaveLength(1);
    const [issue] = sent;
    expect(issue).toMatchObject({
      key: "SHOP-1",
      description: "Chat check: tidy the webhook retries\nKeep it small.",
    });
    expect((await api(`/v1/runs?issue=${issue.id}`)).items, "and no second run").toHaveLength(1);

    await page.goto(`${platform.origin}/teams/${team.id}`);
    const chat = main.getByRole("log", { name: "Conversation" });
    await expect(chat.getByText("chat-start-mark", { exact: true })).toBeVisible();
    await expect(main.getByRole("link", { name: "Open issue" })).toHaveAttribute(
      "href",
      "/issues?issue=SHOP-1",
    );
    const box = main.getByRole("textbox", { name: "Message" });
    await expect(box).toHaveAttribute("placeholder", "Steer Core team on SHOP-1");
    await box.fill("chat-steer-mark");
    await box.press("Enter");
    await expect(chat.getByText("chat-done chat-steer-mark", { exact: true })).toBeVisible({
      timeout: 30_000,
    });
    await expect
      .poll(async () => (await api(`/v1/issues/${issue.id}/comments`)).items[0])
      .toMatchObject({
        body: "chat-steer-mark",
        delivery: "steer",
        delivery_state: "accepted",
      });

    await box.fill("A separate request for later");
    await main.getByRole("button", { name: "How this message is delivered" }).click();
    await page.getByRole("menuitem", { name: /^New issue for Core team/ }).click();
    await expect(page).toHaveURL(`${platform.origin}/issues?issue=SHOP-2`);
    expect((await api("/v1/issues/SHOP-2")).assignee_team_id).toBe(team.id);
  },
);

acceptance(
  "US-14.1",
  "delivers a steer after the current step, stops a step on interrupt, shows receipts and the pending strip, and answers too late",
  async ({ browser, platform, stub, scratch }) => {
    test.setTimeout(150_000);
    const api = await platform.setup();
    const { team } = await startRunWorker({ platform, api, stub, scratch }, [
      {
        when: "Steer check",
        steps: [
          { do: "say", text: "steer-start-mark" },
          { do: "tool", name: "shell", input: { command: "sleep 20" } },
          { do: "say", text: "steer-after {{steers}}" },
          { do: "tool", name: "shell", input: { command: "sleep 60" } },
          { do: "say", text: "unreachable-mark" },
        ],
      },
      { when: "", steps: [{ do: "say", text: "fallback-mark" }] },
    ]);
    const issue = await createIssue(api, { title: "Steer check", assignee_team_id: team.id });
    const { page, log, context } = await watchIssue(browser, platform, issue);
    const box = page.getByRole("textbox", { name: "Message" });
    const strip = page.getByRole("list", { name: "Messages not delivered yet" });
    const row = (text) => strip.getByRole("listitem").filter({ hasText: text });
    const comments = async () => (await api(`/v1/issues/${issue.id}/comments`)).items;
    const queue = async (text) => {
      await page.getByRole("button", { name: "How this message is delivered" }).click();
      await page.getByRole("menuitem", { name: /^Queue/ }).click();
      await box.fill(text);
      await page.getByRole("button", { name: "Queue", exact: true }).click();
    };
    await expect(log.getByText("steer-start-mark", { exact: true })).toBeVisible({
      timeout: 30_000,
    });
    await expect(page.getByRole("button", { name: "Steer", exact: true })).toBeVisible();

    await queue("queued-mark");
    await expect(row("queued-mark")).toContainText("Queued · read when this run ends · Pending");
    for (const name of ["Send now", "Edit", "Cancel this message"]) {
      await expect(row("queued-mark").getByRole("button", { name, exact: true })).toBeVisible();
    }
    await row("queued-mark").getByRole("button", { name: "Edit", exact: true }).click();
    await expect(box).toHaveValue("queued-mark");
    await box.fill("queued-mark edited");
    await page.getByRole("button", { name: "Save edit", exact: true }).click();
    await expect(row("queued-mark edited")).toBeVisible();
    await expect
      .poll(async () => (await comments()).map((c) => [c.body, c.delivery, c.delivery_state]))
      .toEqual([["queued-mark edited", "queue", "pending"]]);

    await queue("cancel-mark");
    await row("cancel-mark")
      .getByRole("button", { name: "Cancel this message", exact: true })
      .click();
    await expect(page.getByText("Message canceled. Rivet never saw it.")).toBeVisible();
    await expect(row("cancel-mark")).toHaveCount(0);
    await expect
      .poll(async () => (await comments()).find((c) => c.body === "cancel-mark")?.delivery_state)
      .toBe("canceled");

    await box.fill("steer-mark");
    await box.press("Enter");
    await expect(row("steer-mark")).toContainText("Steer · read after the current step");
    await expect(row("steer-mark")).toHaveAttribute("data-delivery-state", "delivered", {
      timeout: 5_000,
    });
    await row("steer-mark")
      .getByRole("button", { name: "Cancel this message", exact: true })
      .click();
    await expect(page.getByText("Too late: Rivet has already read this.")).toBeVisible();
    await expect(log.getByText("steer-after steer-mark", { exact: true })).toBeVisible({
      timeout: 40_000,
    });
    const steer = log.getByRole("article", { name: "You" }).filter({ hasText: "steer-mark" });
    await expect(steer).toContainText("Steer · accepted, read after the current step");
    await expect(row("steer-mark")).toHaveCount(0);

    await expect(page.getByRole("status").filter({ hasText: "is running sleep 60" })).toBeVisible({
      timeout: 10_000,
    });
    await box.fill("interrupt-mark");
    await box.press("ControlOrMeta+Shift+Enter");
    await expect(log.getByText("fallback-mark", { exact: true })).toBeVisible({ timeout: 10_000 });
    const interrupt = log
      .getByRole("article", { name: "You" })
      .filter({ hasText: "interrupt-mark" });
    await expect(interrupt).toContainText("Interrupt · accepted, step stopped and read at once");
    await expect(log.getByText("unreachable-mark", { exact: true })).toHaveCount(0);

    let items = [];
    await expect
      .poll(async () => {
        ({ items } = await api(`/v1/issues/${issue.id}/transcript`));
        return items.filter((e) => e.kind === "tool.result").length;
      })
      .toBe(2);
    const byComment = new Map((await comments()).map((c) => [c.body, c]));
    const firstSleep = items.find((e) => e.kind === "tool.result");
    const accepted = items.find((e) => e.kind === "steer.accepted");
    expect(accepted.payload.comment_id).toBe(byComment.get("steer-mark").id);
    expect(accepted.seq).toBeGreaterThan(firstSleep.seq);
    const stopped = items.filter((e) => e.kind === "tool.result")[1];
    expect(stopped.payload.status).toBe("interrupted");
    expect(
      Date.parse(stopped.occurred_at) - Date.parse(byComment.get("interrupt-mark").created_at),
    ).toBeLessThan(2_000);
    for (const mark of ["steer-mark", "interrupt-mark"])
      await expect
        .poll(async () => (await comments()).find((c) => c.body === mark)?.delivery_state)
        .toBe("accepted");

    await expect(strip).toHaveCount(0, { timeout: 30_000 });
    await expect(
      log.getByRole("article", { name: "You" }).filter({ hasText: "queued-mark edited" }),
    ).toBeVisible();
    await context.close();
  },
);

const gremlet = (name, input) => ({ do: "tool", server: "gremlet", name, input });

// A team on the given harness whose lead plays `lead` on a CLI worker started with the stub
// harness, which stands in for every harness, and the organization's key the stub accepts.
async function stubTeam(platform, scratch, stub, harness, lead, subagents = []) {
  const api = await platform.setup();
  const create = (path, data) => api(path, { method: "POST", status: 201, data });
  const script = resolve(scratch, "team-script.json");
  await writeFile(script, JSON.stringify({ lead, subagents }));
  await stubWorker(platform, api, "team-stub", "linux", stub, { script });
  const project = await create("/v1/projects", {
    name: "Core",
    key: "CORE",
    default_pool: "linux",
  });
  await api("/v1/organization/keys", {
    method: "POST",
    data: { harness, api_key: "e2e-not-a-real-key" },
  });
  const team = await create("/v1/teams", {
    project_id: project.id,
    name: "Development",
    harness,
    lead: { name: "Dot", model: "stub-lead" },
  });
  const issue = (title) =>
    create("/v1/issues", { title, project_id: project.id, assignee_team_id: team.id });
  const runs = async ({ id }) => (await api(`/v1/runs?issue=${id}`)).items;
  const comments = async ({ id }) =>
    (await api(`/v1/issues/${id}/comments`)).items.map(({ body }) => body);
  return { api, project, team, issue, runs, comments };
}

// The words a status is shown with, as the web client writes them.
const issueStatusWords = {
  backlog: "Backlog",
  todo: "To do",
  in_progress: "In progress",
  in_review: "In review",
  needs_you: "Needs you",
  blocked: "Blocked",
  done: "Done",
  canceled: "Canceled",
};

acceptance(
  "US-12.5",
  "a run ends with its outcome and note, and both show on the issue and on the team",
  async ({ page, platform, scratch, stub }) => {
    test.setTimeout(180_000);
    const { api, team, issue, runs, comments } = await stubTeam(
      platform,
      scratch,
      stub,
      "claude_code",
      [
        {
          when: "Tidy the backlog",
          steps: [
            gremlet("issue_list", {}),
            gremlet("comment_add", { issue: "CORE-1", body: "Backlog tidied." }),
            gremlet("run_report", {
              outcome: "finished",
              note: "Backlog tidied; three issues left",
            }),
            { do: "say", text: "done" },
          ],
        },
        {
          when: "Wait for the review",
          steps: [
            gremlet("wait_timer", { after_seconds: 3600, note: "Read the review" }),
            gremlet("run_report", { outcome: "waiting", note: "Waiting for the review" }),
            { do: "say", text: "waiting" },
          ],
        },
        {
          when: "Ask about the copy",
          steps: [
            gremlet("ask_question", {
              prompt: "Which headline?",
              options: [
                { label: "The plain one", effect: "Ships as it is" },
                { label: "The bold one", effect: "Rewrites the opener" },
              ],
            }),
            gremlet("run_report", { outcome: "needs_you", note: "One question before the copy" }),
            { do: "say", text: "asked" },
          ],
        },
        {
          when: "Ship the parser",
          steps: [
            gremlet("run_report", { outcome: "failed", note: "The grammar is ambiguous" }),
            { do: "say", text: "cannot" },
          ],
        },
        {
          when: "Audit the logs",
          steps: [
            { do: "tool", name: "shell", input: { command: "sleep 120" } },
            { do: "say", text: "audited" },
          ],
        },
        {
          when: "Read the spec",
          steps: [
            gremlet("run_report", { outcome: "finished", note: "Read it end to end" }),
            { do: "say", text: "read" },
          ],
        },
      ],
    );

    const rows = [
      ["Tidy the backlog", "finished", "Backlog tidied; three issues left"],
      ["Wait for the review", "waiting", "Waiting for the review"],
      ["Ask about the copy", "needs_you", "One question before the copy"],
      ["Ship the parser", "failed", "The grammar is ambiguous"],
    ];
    const filed = [];
    for (const [title, outcome, note] of rows) {
      const created = await issue(title);
      await expect
        .poll(async () => (await runs(created))[0]?.outcome ?? null, { timeout: 45_000 })
        .toBe(outcome);
      expect((await runs(created))[0].note).toBe(note);
      filed.push({ issue: created, outcome, note });
    }
    expect(await comments(filed[0].issue)).toContain("Backlog tidied.");

    const audited = await issue("Audit the logs");
    const running = async () => (await runs(audited))[0];
    await expect.poll(async () => (await running())?.state, { timeout: 45_000 }).toBe("running");
    await api(`/v1/runs/${(await running()).id}/stop`, {
      method: "POST",
      data: { note: "Not needed today" },
    });
    await expect.poll(async () => (await running())?.state, { timeout: 45_000 }).toBe("ended");
    const stopped = await running();
    expect(stopped.outcome).toBe("stopped");
    filed.push({ issue: audited, outcome: "stopped", note: null });

    // A run that reports a note and leaves no comment: the note alone has to carry the outcome on
    // both surfaces, the issue's conversation and the team's finished runs.
    const quiet = await issue("Read the spec");
    await expect
      .poll(async () => (await runs(quiet))[0]?.outcome ?? null, { timeout: 45_000 })
      .toBe("finished");
    expect((await runs(quiet))[0].note).toBe("Read it end to end");
    expect(await comments(quiet)).toEqual([]);
    filed.push({ issue: quiet, outcome: "finished", note: "Read it end to end" });

    await signIn(page, platform);
    const outcomeWords = {
      finished: "Finished",
      waiting: "Waiting",
      needs_you: "Needs you",
      failed: "Failed",
      stopped: "Stopped",
    };
    const statusWord = async (filedIssue) => {
      const { status } = await api(`/v1/issues/${filedIssue.id}`);
      return issueStatusWords[status];
    };
    for (const { issue: filedIssue, outcome, note } of filed) {
      await page.goto(`${platform.origin}/issues?issue=${filedIssue.key}`);
      const log = page.getByRole("log", { name: "Conversation" });
      await expect(log.getByText(outcomeWords[outcome], { exact: true }).first()).toBeVisible({
        timeout: 30_000,
      });
      if (note) await expect(log.getByText(note, { exact: true }).first()).toBeVisible();
      await expect(
        page
          .getByRole("main")
          .getByText(await statusWord(filedIssue), { exact: true })
          .first(),
      ).toBeVisible();
    }

    await page.goto(`${platform.origin}/teams/${team.id}?tab=queue`);
    const finished = page.getByRole("region", { name: "Finished runs" });
    for (const { issue: filedIssue, outcome, note } of filed) {
      const row = finished.getByRole("link").filter({ hasText: filedIssue.title });
      await expect(row).toBeVisible({ timeout: 30_000 });
      await expect(row).toContainText(outcomeWords[outcome]);
      await expect(row).toContainText(await statusWord(filedIssue));
      if (note) await expect(row).toContainText(note);
    }
    await expect(finished.getByRole("link")).toHaveCount(filed.length);
  },
);

// US-13.5: the page reads the credential the team's next run would pay with from the scheduler's
// own decision, so the header names the sign-in the run would use and, when that sign-in is inside
// a limit window, says until when. The server's states, including the refusal across tenants, are
// proved in gremlet-ops::placement.
test("smoke/US-13.5 the team page shows its issues by status, the worker it ran on, its usage and the credential its next run would use with the limit that holds it", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(180_000);
  const api = await platform.setup();
  const resetsAt = new Date(Date.now() + 60 * 60_000);
  const script = resolve(scratch, "atlas-script.json");
  await writeFile(
    script,
    JSON.stringify({
      lead: [
        { when: "Pay the bill", steps: [{ do: "say", text: "paid" }] },
        {
          when: "hit the limit",
          steps: [
            { do: "limit", resets_at: resetsAt.toISOString() },
            { do: "say", text: "back after the reset" },
          ],
        },
      ],
      subagents: [],
    }),
  );
  const workerId = await stubWorker(platform, api, "atlas", "linux", stub, { script });
  await codexLogin(platform, api, workerId);
  const issue = await codexTeam(api);
  const team = (await api("/v1/teams")).items.find((entry) => entry.name === "Builders");
  const paid = await issue("Pay the bill");
  await expect
    .poll(
      async () => (await runs(api, paid)).map((run) => [run.state, run.blocked_reason ?? null]),
      { timeout: 30_000 },
    )
    .toEqual([["ended", null]]);
  expect((await login(api, workerId, "codex"))?.state).toBe("signed_in");

  await signIn(page, platform);
  await page.goto(`${platform.origin}/teams/${team.id}?tab=queue`);
  const worker = (await api("/v1/workers")).items.find((entry) => entry.id === workerId);
  const where = page.getByRole("region", { name: "Where the team runs" });
  await expect(where).toBeVisible({ timeout: 30_000 });
  await expect(where.getByRole("link", { name: worker.name })).toHaveAttribute(
    "href",
    `/workers/${workerId}`,
  );
  const credential = where.getByRole("link", { name: /^Next run: Codex CLI · OpenAI$/ });
  await expect(credential).toHaveAttribute("href", `/workers/${workerId}`);
  await expect(where).not.toContainText("limited until");

  const limited = await issue("hit the limit");
  await expect
    .poll(async () => (await login(api, workerId, "codex"))?.limited_until ?? null, {
      timeout: 45_000,
    })
    .not.toBeNull();
  const limitedLogin = await login(api, workerId, "codex");
  expect(Math.abs(Date.parse(limitedLogin.limited_until) - resetsAt.getTime())).toBeLessThan(1000);
  const queued = await issue("Queue the next one");
  expect(["todo", "in_progress", "blocked"]).toContain(
    (await api(`/v1/issues/${queued.id}`)).status,
  );
  const usage = (await api(`/v1/usage?group_by=team&team_id=${team.id}`)).items[0];
  const tokens = usage.input_tokens + usage.output_tokens;

  await page.reload();
  const waiting = where.getByRole("link", {
    name: /^Next run: Codex CLI · OpenAI, limited until /,
  });
  await expect(waiting).toHaveAttribute("href", `/workers/${workerId}`);
  const until = new Intl.DateTimeFormat("en", { dateStyle: "medium", timeStyle: "short" }).format(
    resetsAt,
  );
  await expect(waiting).toContainText(`limited until ${until}`);
  expect(tokens).toBeGreaterThan(0);
  const usageChip = where.getByRole("link", { name: /this week$/ });
  await expect(usageChip).toHaveAttribute("href", "/usage");
  await expect(usageChip).toContainText(
    usage.duration_ms < 60_000 ? "<1 min this week" : "this week",
  );

  const grouping = page.getByRole("region", { name: "Issues by status" });
  await expect(grouping).toBeVisible({ timeout: 30_000 });
  for (const entry of [paid, limited, queued]) {
    const live = await api(`/v1/issues/${entry.id}`);
    const section = grouping.getByRole("region", { name: issueStatusWords[live.status] });
    await expect(section.getByRole("link").filter({ hasText: entry.title })).toBeVisible();
  }
});

// US-03.3, IAM-4: who sees a private project. The panel is the way in — a grant to a team opens
// what it names to that team's runs, never to a member on their own — and the team's own page is
// where its work shows, while a sibling team's page carries none of it.
test("smoke/US-03.3 the access panel gives a private project to a team, and that team's work shows where a sibling team's does not", async ({
  page,
  platform,
  scratch,
  stub,
}) => {
  test.setTimeout(180_000);
  const api = await platform.setup();
  const create = (path, data) => api(path, { method: "POST", status: 201, data });
  const script = resolve(scratch, "access-script.json");
  await writeFile(
    script,
    JSON.stringify({
      lead: [{ when: "Read the plan", steps: [{ do: "say", text: "read" }] }],
      subagents: [],
    }),
  );
  const workerId = await stubWorker(platform, api, "atlas", "linux", stub, { script });
  await codexLogin(platform, api, workerId);
  const project = await create("/v1/projects", {
    name: "Field Guide",
    key: "FG",
    default_pool: "linux",
    visibility: "private",
  });
  const editors = await create("/v1/teams", {
    project_id: project.id,
    name: "Editors",
    harness: "codex",
    lead: { name: "Ink" },
  });
  const cartographers = await create("/v1/teams", {
    project_id: project.id,
    name: "Cartographers",
    harness: "codex",
    lead: { name: "Pen" },
    parent_team_id: editors.id,
  });
  const plan = await create("/v1/issues", {
    title: "Read the plan",
    project_id: project.id,
    assignee_team_id: editors.id,
  });
  await expect
    .poll(async () => (await api(`/v1/runs?issue=${plan.id}`)).items.map((run) => run.state), {
      timeout: 30_000,
    })
    .toEqual(["ended"]);

  await signIn(page, platform);
  await page.goto(`${platform.origin}/projects/${project.id}?tab=settings`);
  const panel = page.getByRole("region", { name: "Who has access" });
  await expect(panel).toContainText("Nobody else has access.", { timeout: 30_000 });
  await panel.getByRole("button", { name: "Give access" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("checkbox", { name: "Editors" }).check();
  await dialog.getByRole("button", { name: "Give access" }).click();
  await expect(panel.getByText("Editors")).toBeVisible();
  await expect(panel).not.toContainText("Nobody else has access.");

  await page.goto(`${platform.origin}/teams/${editors.id}?tab=queue`);
  const editorsIssues = page.getByRole("region", { name: "Issues by status" });
  await expect(editorsIssues).toBeVisible({ timeout: 30_000 });
  await expect(editorsIssues.getByRole("link").filter({ hasText: "Read the plan" })).toBeVisible();
  await page.goto(`${platform.origin}/teams/${cartographers.id}?tab=queue`);
  await expect(page.getByRole("region", { name: "Issues by status" })).toBeVisible({
    timeout: 30_000,
  });
  await expect(page.getByText("Read the plan")).toHaveCount(0);

  await page.goto(`${platform.origin}/projects/${project.id}?tab=settings`);
  await panel.getByRole("button", { name: "Remove access" }).click();
  await expect(panel).toContainText("Nobody else has access.");
});

acceptance(
  "US-15.5",
  "a timer and a background command each wake the issue while the team takes other work",
  async ({ platform, scratch, stub }) => {
    const { issue, runs, comments } = await stubTeam(platform, scratch, stub, "codex", [
      {
        when: "Look again after the timer",
        steps: [
          gremlet("comment_add", { issue: "CORE-1", body: "Woken by the timer." }),
          { do: "say", text: "timer" },
        ],
      },
      {
        when: "Read the build output",
        steps: [
          gremlet("comment_add", { issue: "CORE-1", body: "Woken by the build." }),
          { do: "say", text: "built" },
        ],
      },
      {
        when: "Watch the build",
        steps: [
          gremlet("command_start_background", { command: "sleep 12; echo built", name: "build" }),
          gremlet("wait_command", { command_id: "{{last_id}}", note: "Read the build output" }),
          gremlet("wait_timer", { after_seconds: 5, note: "Look again after the timer" }),
          gremlet("run_report", { outcome: "waiting", note: "Waiting for the build" }),
          { do: "say", text: "waiting" },
        ],
      },
      {
        when: "Answer the side question",
        steps: [
          gremlet("comment_add", { issue: "CORE-2", body: "Answered." }),
          { do: "say", text: "answered" },
        ],
      },
    ]);
    const watch = await issue("Watch the build");
    expect(watch.key).toBe("CORE-1");
    await expect.poll(async () => (await runs(watch))[0]?.state, { timeout: 30_000 }).toBe("ended");
    const [first] = await runs(watch);
    expect(first, JSON.stringify(first)).toMatchObject({ outcome: "waiting" });

    const side = await issue("Answer the side question");
    await expect
      .poll(async () => (await runs(side))[0]?.outcome ?? null, { timeout: 30_000 })
      .toBe("finished");
    expect(await comments(side)).toContain("Answered.");

    await expect
      .poll(async () => comments(watch), { timeout: 45_000 })
      .toEqual(expect.arrayContaining(["Woken by the timer.", "Woken by the build."]));
    await expect
      .poll(async () => (await runs(watch)).map(({ outcome }) => outcome ?? null), {
        timeout: 30_000,
      })
      .toEqual(["finished", "waiting", "waiting"]);
  },
);

acceptance(
  "US-12.1",
  "creating a one-sentence issue for a team in the command palette starts a run of its lead",
  async ({ page, platform, scratch, stub }) => {
    const title = "Organize the upcoming release";
    const { api, project, team } = await stubTeam(platform, scratch, stub, "codex", [
      { when: title, steps: [{ do: "say", text: "Planning the release." }] },
    ]);
    await page.goto(`${platform.origin}/sign-in`);
    await page.getByLabel("Email").fill(admin.email);
    await page.getByLabel("Password", { exact: true }).fill(admin.password);
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    await expect(page).toHaveURL(`${platform.origin}/issues`);
    await expect(page.getByRole("button", { name: "Command palette" })).toBeVisible();

    await page.keyboard.press(process.platform === "darwin" ? "Meta+k" : "Control+k");
    const palette = page.getByRole("dialog", { name: "Command palette" });
    const search = palette.getByRole("combobox");
    await expect(search).toBeFocused();
    await search.fill(title);
    await expect(palette.getByRole("option", { name: `New issue: ${title}` })).toBeVisible();
    await search.press("Enter");
    const composer = page.getByRole("dialog", { name: "New issue" });
    await expect(composer.getByLabel("What needs doing?")).toHaveValue(title);
    await composer.getByLabel("Project", { exact: true }).selectOption({ label: "Core" });
    await composer.getByLabel("Team", { exact: true }).selectOption({ label: "Development" });
    await composer
      .getByLabel("What needs doing?")
      .press(process.platform === "darwin" ? "Meta+Enter" : "Control+Enter");
    await expect(composer).toBeHidden();

    const { items } = await api(`/v1/issues?project_id=${project.id}`);
    expect(items).toEqual([
      expect.objectContaining({ key: "CORE-1", title, assignee_team_id: team.id }),
    ]);
    const [issue] = items;
    const run = async () => (await api(`/v1/runs?issue=${issue.id}`)).items[0];
    await expect.poll(async () => (await run())?.state, { timeout: 30_000 }).toBe("ended");
    expect(await run()).toMatchObject({ team_id: team.id, outcome: "finished" });
    const said = (await api(`/v1/issues/${issue.id}/transcript?limit=200`)).items
      .filter((event) => event.kind === "message")
      .map((event) => event.payload.text);
    expect(said).toContain("Planning the release.");
  },
);

acceptance(
  "US-26.2",
  "restarting the platform mid-run loses no run, trigger, wait, or event",
  async ({ platform, scratch, stub }) => {
    const { issue, runs, comments, api } = await stubTeam(platform, scratch, stub, "codex", [
      {
        when: "Back after the restart",
        steps: [
          gremlet("comment_add", { issue: "CORE-1", body: "Woken after the restart." }),
          { do: "say", text: "woken" },
        ],
      },
      {
        when: "slow and steady",
        steps: [
          gremlet("wait_timer", { after_seconds: 8, note: "Back after the restart" }),
          { do: "say", text: "one" },
          { do: "tool", name: "shell", input: { command: "sleep 4" } },
          { do: "say", text: "two" },
        ],
      },
    ]);
    const steady = await issue("slow and steady");
    const transcript = async () =>
      (await api(`/v1/issues/${steady.id}/transcript?limit=200`)).items;
    const said = async () =>
      (await transcript())
        .filter((e) => e.kind === "message" && !e.backfilled)
        .map((e) => e.payload.text);
    await expect.poll(said, { timeout: 30_000 }).toContain("one");

    await platform.restart();
    await expect
      .poll(async () => (await runs(steady)).at(-1)?.state, { timeout: 30_000 })
      .toBe("ended");
    expect((await runs(steady)).at(-1)).toMatchObject({ outcome: "waiting" });
    await expect
      .poll(async () => comments(steady), { timeout: 30_000 })
      .toContain("Woken after the restart.");
    await expect
      .poll(async () => (await runs(steady)).map(({ outcome }) => outcome ?? null), {
        timeout: 30_000,
      })
      .toEqual(["finished", "waiting"]);
    expect(await said()).toEqual(["one", "two", "woken"]);
    const seqs = (await transcript()).map((e) => e.seq);
    expect(seqs).toEqual(seqs.map((_, i) => seqs[0] + i));
  },
);

acceptance(
  "US-17.1",
  "each kind of ask moves the issue to Needs you, names who may answer and what each answer does, is disabled for everyone else, and the answer starts a run",
  async ({ page, platform, stub, scratch }) => {
    test.setTimeout(180_000);
    const api = await platform.setup();
    const organization = await api("/v1/organization");
    const member = await platform.addMember(organization.id);
    const { team } = await startRunWorker({ platform, api, stub, scratch }, [
      { when: "Read the answers", steps: [{ do: "say", text: "answers-read-mark" }] },
      {
        when: "Pick the cache",
        steps: [
          gremlet("ask_question", {
            prompt: "Which cache should the service use?",
            options: [
              { label: "Redis", effect: "Adds a Redis service to the deploy" },
              { label: "In memory", effect: "Keeps the cache inside the process" },
            ],
            note: "Read the answers",
          }),
          gremlet("ask_secret", { prompt: "The cache password", name: "CACHE_PASSWORD" }),
          gremlet("ask_manual_step", {
            prompt: "Sign in to the cache console",
            command: "cachectl login",
          }),
          gremlet("ask_approval", {
            summary: "Post the cache plan on the issue",
            tool: "comment_add",
            input: { issue: "SHOP-1", body: "cache-plan-mark" },
          }),
          { do: "tool", name: "shell", input: { command: "cachectl status" }, ask: true },
          { do: "say", text: "asked-mark" },
        ],
      },
      { when: "", steps: [{ do: "say", text: "woken-mark" }] },
    ]);
    const issue = await createIssue(api, { title: "Pick the cache", assignee_team_id: team.id });
    await expect
      .poll(async () => (await runs(api, issue)).at(-1)?.state, { timeout: 30_000 })
      .toBe("ended");
    await api(`/v1/issues/${issue.id}/update`, {
      method: "POST",
      data: { responsible_member_id: member.memberId },
    });

    await signIn(page, platform);
    await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
    const cards = page.locator("[data-request]");
    await expect(cards).toHaveCount(5, { timeout: 30_000 });
    const card = (kind) => page.locator(`[data-request="${kind}"]`);
    const status = page.getByRole("status").and(page.locator("[data-status]"));
    await expect(status).toHaveAttribute("data-status", "needs");
    await expect(status).toContainText("Needs you");
    await expect(status).toContainText("Which cache should the service use?");

    const question = card("question");
    await expect(question).toContainText("Core team asks a question");
    await expect(question.getByRole("button", { name: /Redis/ })).toHaveAccessibleDescription(
      "Adds a Redis service to the deploy",
    );
    await expect(question).toContainText("Keeps the cache inside the process");
    await expect(card("secret")).toContainText("It is never shown again.");
    await expect(card("manual_step")).toContainText("cachectl login");
    await expect(card("approval")).toContainText("comment.add");
    await expect(card("approval").locator("[data-arguments]")).toContainText("cache-plan-mark");
    await expect(card("permission")).toContainText("Rivet tried to use shell");
    await expect(card("permission").locator("[data-target]")).toHaveText("cachectl status");
    for (const kind of ["question", "secret", "manual_step", "approval", "permission"]) {
      await expect(card(kind).locator("[data-reason]")).toContainText(
        /^Only Acceptance Member can (answer|decide): they are responsible for this issue\./,
      );
    }
    await expect(question.getByRole("button", { name: /Redis/ })).toBeDisabled();
    await expect(card("approval").getByRole("button", { name: "Approve" })).toBeDisabled();
    await expect(card("secret").getByRole("button", { name: "Save" })).toBeDisabled();

    await card("question").getByRole("button", { name: "Take over this issue" }).click();
    await expect(page.locator("[data-reason]")).toHaveCount(0);
    expect((await api(`/v1/issues/${issue.id}`)).responsible_member_id).not.toBe(member.memberId);

    await card("secret").getByPlaceholder("CACHE_PASSWORD").fill("e2e-cache-secret");
    await card("secret").getByRole("button", { name: "Save" }).click();
    await expect(card("secret")).toHaveCount(0);
    await card("manual_step").getByPlaceholder("Add a note (optional)").fill("Signed in");
    await card("manual_step").getByRole("button", { name: "Done" }).click();
    await expect(card("manual_step")).toHaveCount(0);
    await card("approval").getByRole("button", { name: "Approve" }).click();
    await expect(card("approval")).toHaveCount(0);
    await card("permission").getByRole("button", { name: "Deny" }).click();
    await expect(card("permission")).toHaveCount(0);
    await question.focus();
    await page.keyboard.press("1");
    await expect(cards).toHaveCount(0);

    const asks = (await api(`/v1/asks?issue=${issue.id}`)).items;
    expect(Object.fromEntries(asks.map((ask) => [ask.kind, ask.answer]))).toMatchObject({
      question: { choice: "Redis", effect: "Adds a Redis service to the deploy" },
      secret: { secret_name: "CACHE_PASSWORD", stored: true },
      manual_step: { done: true, text: "Signed in" },
    });
    expect(JSON.stringify(asks)).not.toContain("e2e-cache-secret");
    const approvals = (await api(`/v1/approvals?issue=${issue.id}`)).items;
    expect(
      Object.fromEntries(approvals.map(({ gate, state }) => [gate ?? "asked", state])),
    ).toEqual({
      asked: "executed",
      harness_permission: "rejected",
    });
    await expect
      .poll(async () => (await api(`/v1/issues/${issue.id}/comments`)).items.map((c) => c.body))
      .toContain("cache-plan-mark");
    await expect
      .poll(async () => (await runs(api, issue)).length, { timeout: 30_000 })
      .toBeGreaterThan(1);
    await expect(status).not.toHaveAttribute("data-status", "needs");
  },
);

acceptance(
  "US-13.6",
  "opens a shell in the issue's workspace beside a running run, reattaches after a reload, and closes it",
  async ({ page, platform, stub, scratch }) => {
    test.setTimeout(150_000);
    const api = await platform.setup();
    const { team } = await startRunWorker({ platform, api, stub, scratch }, [
      {
        when: "Terminal check",
        steps: [
          { do: "say", text: "terminal-start-mark" },
          { do: "tool", name: "shell", input: { command: "sleep 25" } },
          { do: "say", text: "terminal-done-mark" },
        ],
      },
    ]);
    const issue = await createIssue(api, { title: "Terminal check", assignee_team_id: team.id });
    await signIn(page, platform);
    await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
    const log = page.getByRole("log", { name: "Conversation" });
    await expect(log.getByText("terminal-start-mark", { exact: true })).toBeVisible({
      timeout: 30_000,
    });

    await page.getByRole("button", { name: "Terminal", exact: true }).click();
    await expect(page).toHaveURL(`${platform.origin}/issues?issue=${issue.key}&pane=terminal`);
    const pane = page.getByRole("complementary", { name: "Issue context" });
    await expect(pane.getByRole("tab", { name: "Terminal" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await expect(pane).toContainText("The team keeps working and does not see what you do here.");
    await pane.getByRole("button", { name: "Open a terminal" }).click();
    await expect(pane.getByRole("button", { name: "Close", exact: true })).toBeVisible({
      timeout: 20_000,
    });
    const screen = pane.getByRole("log", { name: `Terminal in the workspace of ${issue.key}` });
    async function typeUntil(command, expected) {
      await expect(async () => {
        await screen.click();
        await page.keyboard.type(`${command}\n`);
        await expect(screen).toContainText(expected, { timeout: 3_000 });
      }).toPass({ timeout: 30_000 });
    }
    await typeUntil("echo gremlet-$((40+2))", "gremlet-42");

    await page.reload();
    await expect(pane.getByRole("button", { name: "Close", exact: true })).toBeVisible({
      timeout: 20_000,
    });
    await typeUntil("echo gremlet-$((40+3))", "gremlet-43");
    await expect(log.getByText("terminal-done-mark", { exact: true })).toBeVisible({
      timeout: 60_000,
    });

    await pane.getByRole("button", { name: "Close", exact: true }).click();
    await expect(pane.locator("[data-close-reason]")).toHaveAttribute(
      "data-close-reason",
      "closed",
    );
    await expect(pane).toContainText("You closed this terminal.");
    await expect(pane.getByRole("button", { name: "Open again" })).toBeVisible();
    expect((await api(`/v1/workspace-terminals?issue=${issue.id}`)).items).toEqual([]);
  },
);

test("smoke/provider-logins lists every oh-my-pi provider login of a worker, chooses one, and starts the run that waited for it", async ({
  page,
  platform,
  scratch,
  stub,
}) => {
  const api = await platform.setup();
  const create = (path, data) => api(path, { method: "POST", status: 201, data });
  const script = resolve(scratch, "provider-script.json");
  await writeFile(
    script,
    JSON.stringify({
      lead: [{ when: "", steps: [{ do: "say", text: "provider-done" }] }],
      subagents: [],
    }),
  );
  // oh-my-pi signed in to three providers on the computer outside Gremlet before the worker
  // starts, where the stub keeps its logins for the worker.
  const providers = ["anthropic", "openai-codex", "xai-oauth"];
  const home = resolve(scratch, "omp-providers", "homes", "stub");
  await mkdir(home, { recursive: true, mode: 0o700 });
  await writeFile(
    resolve(home, "login.json"),
    JSON.stringify(
      Object.fromEntries(
        providers.map((provider) => [
          provider,
          { provider, identity: "member@example.test", plan: "stub-pro", token: "token-e2e" },
        ]),
      ),
    ),
  );
  const workerId = await stubWorker(platform, api, "omp-providers", "linux", stub, { script });
  const ompLogins = async () =>
    (await api(`/v1/workers/logins?worker_id=${workerId}`)).items.filter(
      (login) => login.harness === "oh_my_pi",
    );
  await expect
    .poll(
      async () =>
        (await ompLogins())
          .filter((login) => login.state === "signed_in")
          .map((login) => login.provider)
          .sort(),
      { timeout: 60_000 },
    )
    .toEqual(providers);

  await signIn(page, platform);
  await page.goto(`${platform.origin}/workers/${workerId}`);
  const row = page
    .getByRole("main")
    .getByRole("list", { name: "Harnesses" })
    .getByRole("listitem", { name: "oh-my-pi" });
  const list = row.getByRole("list", { name: "oh-my-pi providers" });
  const line = (provider) => list.locator(`li[data-provider="${provider}"]`);
  const state = (provider) => line(provider).locator("[data-provider-state]");
  for (const provider of providers)
    await expect(state(provider)).toContainText("Notice not read yet");
  await expect(row.getByRole("button", { name: "Sign in to another provider" })).toBeVisible();

  const readNotice = async (provider) => {
    await line(provider).getByRole("button", { name: "Read the notice" }).click();
    const dialog = page.getByRole("dialog", { name: "Provider risk warning" });
    await dialog.getByLabel("I have read the provider's terms.").check();
    const query = new URLSearchParams({ worker_id: workerId, harness: "oh_my_pi", provider });
    const notice = await api(`/v1/workers/logins/notice?${query}`);
    if (notice.confirmation)
      await dialog.getByLabel("Provider confirmation").fill(notice.confirmation);
    await dialog.getByRole("button", { name: "Use this login" }).click();
    await expect(dialog).toBeHidden();
  };
  await readNotice("anthropic");
  await expect(state("anthropic")).toContainText("In use");
  await expect(row).toContainText("Signed in · anthropic");

  const project = await create("/v1/projects", {
    name: "Core",
    key: "CORE",
    default_pool: "linux",
  });
  const team = await create("/v1/teams", {
    project_id: project.id,
    name: "Development",
    harness: "oh_my_pi",
    lead: { name: "Dot", model: "openai-codex/stub-lead" },
  });
  const issue = await createIssue(api, {
    title: "Answer on the chosen provider",
    project_id: project.id,
    assignee_team_id: team.id,
  });
  await expect
    .poll(async () => (await runs(api, issue))[0]?.blocked_reason, { timeout: 30_000 })
    .toBe("login_provider_mismatch");

  await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
  const status = page.getByRole("status").and(page.locator("[data-status]"));
  // The page names the cause the scheduler blocked the run with, in its own words.
  await expect(status).toContainText(
    "The worker's chosen login is another provider than the team's model.",
  );
  await page.getByRole("link", { name: "Change provider" }).click();
  await expect(page).toHaveURL(`${platform.origin}/workers/${workerId}#provider-openai-codex`);
  await expect(line("openai-codex")).toBeInViewport();
  await expect(line("openai-codex").locator("[data-needed]")).toHaveText("A waiting team needs it");
  await expect(list.locator("[data-needed]")).toHaveCount(1);

  await readNotice("openai-codex");
  await expect(state("openai-codex")).toContainText("In use");
  await expect(state("anthropic")).toContainText("Notice read");
  await expect(state("xai-oauth")).toContainText("Notice not read yet");
  expect((await ompLogins()).find((login) => login.chosen)?.provider).toBe("openai-codex");
  await expect
    .poll(async () => (await runs(api, issue))[0]?.outcome ?? null, { timeout: 30_000 })
    .toBe("finished");

  await line("anthropic").getByRole("button", { name: "Use this login" }).click();
  await expect(state("anthropic")).toContainText("In use");
  await expect(state("openai-codex")).toContainText("Notice read");
  await expect(
    page.getByRole("main").getByRole("status").filter({ hasText: "Gremlet now uses" }),
  ).toHaveText(/^Gremlet now uses the anthropic login on /);
  expect((await ompLogins()).find((login) => login.chosen)?.provider).toBe("anthropic");
});

// A development team on the stub harness tagged engineering, with a qa subagent, for the context
// screens: its lead plays `lead`, where "@team" stands for the team's id, and the browser is signed
// in on the team's Context tab.
async function contextTeam(platform, scratch, stub, page, lead = []) {
  const setup = await stubTeam(platform, scratch, stub, "claude_code", lead);
  const { api, team } = setup;
  const script = resolve(scratch, "team-script.json");
  await writeFile(script, (await readFile(script, "utf8")).replaceAll("@team", team.id));
  await api(`/v1/teams/${team.id}/update`, {
    method: "POST",
    data: { disciplines: ["engineering"] },
  });
  await api(`/v1/teams/${team.id}/agents`, {
    method: "POST",
    status: 201,
    data: { name: "Gasket", handle: "qa", role_description: "Tries to break it" },
  });
  const rule = (data) =>
    api("/v1/rules", {
      method: "POST",
      data: { load_mode: "always", selector: {}, enabled: true, ...data },
    });
  const toolResults = async ({ id }) =>
    (await api(`/v1/issues/${id}/transcript`)).items
      .filter((event) => event.kind === "tool.result")
      .map((event) => JSON.stringify(event.payload));
  await signIn(page, platform);
  const open = async (view) => {
    await page.goto(`${platform.origin}/teams/${team.id}?tab=context`);
    await page.getByRole("button", { name: view, exact: true }).click();
  };
  return { ...setup, rule, toolResults, open };
}

const ruleRow = (scope, key) => scope.locator(`li[data-rule="${key}"]`);

test("smoke/WP-38-version-history a team's rule and its memory entry keep every version with who wrote each, and an earlier version comes back as a new one", async ({
  page,
  platform,
  scratch,
  stub,
}) => {
  const { api, team, issue, runs, rule, toolResults, open } = await contextTeam(
    platform,
    scratch,
    stub,
    page,
    [
      {
        when: "Recall how CI behaves",
        steps: [gremlet("memory_get", { key: "ci-notes" }), { do: "say", text: "recalled" }],
      },
    ],
  );
  await rule({
    owner_type: "team",
    team_id: team.id,
    key: "style",
    description: "How the team writes",
    body: "Write plainly.",
  });

  await open("Rules");
  const own = page.getByRole("region", { name: "Rules Development owns" });
  await expect(ruleRow(own, "style")).toContainText("v1 · You");
  await ruleRow(own, "style").getByRole("button").click();
  const editor = page.getByRole("dialog", { name: "Edit rule" });
  await editor.getByRole("textbox", { name: "Text" }).fill("Write plainly.\nShort sentences.");
  await editor.getByRole("button", { name: "Save rule" }).click();
  await expect(editor).toBeHidden();
  await expect(ruleRow(own, "style")).toContainText("v2 · You");

  await ruleRow(own, "style").getByRole("button").click();
  const versions = editor.getByRole("region", { name: "Versions" });
  await expect(versions.locator("[data-version]")).toHaveCount(2);
  await versions.locator('[data-version="1"] summary').click();
  await expect(versions.locator('[data-version="1"]')).toContainText("Write plainly.");
  await expect(versions.locator('[data-version="1"]')).toContainText("You");
  await versions
    .locator('[data-version="1"]')
    .getByRole("button", { name: "Roll back to v1" })
    .click();
  await expect(versions.locator('[data-version="2"]')).not.toContainText("Current");
  await expect(versions.locator('[data-version="3"]')).toContainText("Restored from v1");
  await expect(versions.locator('[data-version="3"]')).toContainText("Current");
  await editor.getByRole("button", { name: "Cancel" }).click();
  await expect(ruleRow(own, "style")).toContainText("v3 · You");

  const [stored] = (await api(`/v1/rules?team_id=${team.id}&kind=rule`)).items;
  expect(stored).toMatchObject({ key: "style", current_version: 3 });
  expect(stored.version).toMatchObject({ body: "Write plainly.", restored_from_version: 1 });

  await api("/v1/memory/ci-notes", {
    method: "POST",
    data: { team_id: team.id, description: "How CI behaves", body: "Rerun once." },
  });
  await open("Memory");
  const entries = page.getByRole("list", { name: "Memory entries" });
  const entry = entries.locator('li[data-memory="ci-notes"]');
  await entry.getByRole("button").click();
  const memory = page.getByRole("dialog", { name: "Memory entry" });
  await memory.getByLabel("Body").fill("Rerun once, then investigate.");
  await memory.getByRole("button", { name: "Save", exact: true }).click();
  await expect(memory).toBeHidden();
  await expect(entry).toContainText("v2");

  await entry.getByRole("button").click();
  const kept = memory.getByRole("region", { name: "Versions" });
  await expect(kept.locator("[data-version]")).toHaveCount(2);
  await kept.locator('[data-version="1"] summary').click();
  await expect(kept.locator('[data-version="1"]')).toContainText("Rerun once.");
  await kept.locator('[data-version="1"]').getByRole("button", { name: "Restore v1" }).click();
  await expect(kept.locator('[data-version="3"]')).toContainText("Restored from v1");
  await memory.getByRole("button", { name: "Cancel" }).click();
  await expect(entry).toContainText("v3");

  const back = await api(`/v1/memory/ci-notes?team_id=${team.id}`);
  expect(back.version).toMatchObject({ body: "Rerun once.", restored_from_version: 1 });

  const recalled = await issue("Recall how CI behaves");
  await expect
    .poll(async () => (await runs(recalled))[0]?.state, { timeout: 30_000 })
    .toBe("ended");
  expect((await toolResults(recalled)).join("\n")).toContain("Rerun once.");
});

acceptance(
  "US-11.6",
  "the effective context of the lead and a subagent explains every rule that applies and every one that does not, and is a toolset operation",
  async ({ page, platform, scratch, stub }) => {
    const { api, team, issue, runs, rule, toolResults, open } = await contextTeam(
      platform,
      scratch,
      stub,
      page,
      [
        {
          when: "Explain what Gasket is told",
          steps: [
            gremlet("context_effective", { team_id: "@team", agent: "qa" }),
            { do: "say", text: "explained" },
          ],
        },
      ],
    );
    await rule({
      owner_type: "organization",
      key: "merge-policy",
      description: "Never merge alone",
      body: "Ask before merging.",
    });
    await rule({
      owner_type: "organization",
      key: "eng-style",
      description: "How engineers write code",
      body: "Small commits.",
      selector: { disciplines: ["engineering"] },
    });
    await rule({
      owner_type: "organization",
      key: "planning",
      description: "How goals become issues",
      body: "Plan in issues.",
      selector: { disciplines: ["management"] },
    });
    await rule({
      owner_type: "organization",
      key: "lead-notes",
      description: "How the lead delegates",
      body: "Delegate with a brief.",
      load_mode: "index",
      selector: { roles: ["lead"] },
    });
    await rule({
      owner_type: "organization",
      key: "bug-triage",
      description: "Reproduce before fixing",
      body: "Reproduce it first.",
      load_mode: "trigger",
      selector: { labels: ["bug"] },
    });

    await open("Effective context");
    const view = page.getByRole("region", { name: "What Dot is told" });
    const always = view.getByRole("region", { name: "Always", exact: true });
    for (const chip of [
      "Organization",
      "Platform · v1",
      "to disciplines: engineering",
      "System text",
    ]) {
      await expect(ruleRow(always, "eng-style")).toContainText(chip);
    }
    await expect(ruleRow(always, "merge-policy")).toContainText("to Everyone");
    const index = view.getByRole("region", { name: "Index", exact: true });
    await expect(ruleRow(index, "lead-notes")).toContainText("to roles: lead");
    await expect(ruleRow(index, "lead-notes")).toContainText("Toolset: rule_read");
    await expect(view.getByRole("region", { name: "Trigger", exact: true })).toContainText(
      "None for this choice",
    );

    await view.getByRole("button", { name: /^Not applied/ }).click();
    const notApplied = view.getByRole("list", { name: "Not applied" });
    await expect(ruleRow(notApplied, "planning")).toContainText(
      "Addressed to management; Dot is tagged engineering.",
    );
    await expect(ruleRow(notApplied, "bug-triage")).toContainText(
      "Addressed to the labels bug. Choose a label to see it apply.",
    );

    await page.getByLabel("On an issue labelled").fill("bug");
    await page.getByRole("button", { name: "Show", exact: true }).click();
    const trigger = view.getByRole("region", { name: "Trigger", exact: true });
    await expect(ruleRow(trigger, "bug-triage")).toContainText("Opening message of the run");
    await expect(ruleRow(trigger, "bug-triage")).toContainText("to labels: bug");

    await page.getByRole("button", { name: /Gasket/ }).click();
    const gasket = page.getByRole("region", { name: "What Gasket is told" });
    await expect(
      ruleRow(gasket.getByRole("region", { name: "Always", exact: true }), "eng-style"),
    ).toBeVisible();
    await gasket.getByRole("button", { name: /^Not applied/ }).click();
    await expect(
      ruleRow(gasket.getByRole("list", { name: "Not applied" }), "lead-notes"),
    ).toContainText("Addressed to lead, not to Gasket.");

    const explain = await issue("Explain what Gasket is told");
    await expect
      .poll(async () => (await runs(explain))[0]?.state, { timeout: 30_000 })
      .toBe("ended");
    const viaToolset = (await toolResults(explain)).join("\n");
    const viaApi = await api(`/v1/context/effective?team_id=${team.id}&agent=qa`);
    const qa = viaApi.agents.find((agent) => agent.handle === "qa");
    expect(qa.applied.map(({ rule }) => rule.key)).toEqual(
      expect.arrayContaining(["eng-style", "merge-policy"]),
    );
    for (const { rule: applied } of qa.applied) expect(viaToolset).toContain(applied.key);
    for (const { rule: excluded } of qa.excluded) expect(viaToolset).toContain(excluded.key);
  },
);

acceptance(
  "US-11.2",
  "a team rule replaces a project rule of the same key, and a broader rule switched off shows with its reason",
  async ({ page, platform, scratch, stub }) => {
    const { project, rule, open } = await contextTeam(platform, scratch, stub, page);
    await rule({
      owner_type: "project",
      project_id: project.id,
      key: "review-notes",
      description: "What a review needs",
      body: "Project review notes.",
    });
    await rule({
      owner_type: "organization",
      key: "pr-style",
      description: "How pull requests are described",
      body: "One change per pull request.",
    });

    await open("Rules");
    const broader = page.getByRole("region", { name: "Rules from broader owners" });
    await ruleRow(broader, "review-notes")
      .getByRole("button", { name: "Replace for this team" })
      .click();
    const editor = page.getByRole("dialog", { name: "New rule" });
    await expect(editor.getByLabel("Key")).toHaveValue("review-notes");
    await editor
      .getByRole("textbox", { name: "Description" })
      .fill("What a review needs in this team");
    await editor.getByRole("textbox", { name: "Text" }).fill("Team review notes.");
    await expect(editor.getByTestId("who-gets-this")).toContainText(
      "Dot, Gasket · 2 of 2 agents in Development.",
    );
    await editor.getByRole("button", { name: "Save rule" }).click();
    await expect(editor).toBeHidden();
    await expect(ruleRow(broader, "review-notes")).toContainText("Replaced for this team");
    await ruleRow(broader, "pr-style")
      .getByRole("button", { name: "Switch off for this team" })
      .click();
    await expect(ruleRow(broader, "pr-style")).toContainText("Switched off for this team");
    const own = page.getByRole("region", { name: "Rules Development owns" });
    await expect(ruleRow(own, "pr-style")).toContainText("Switches off the broader rule");

    await page.getByRole("button", { name: "Effective context", exact: true }).click();
    const view = page.getByRole("region", { name: "What Dot is told" });
    const applied = ruleRow(
      view.getByRole("region", { name: "Always", exact: true }),
      "review-notes",
    );
    await expect(applied).toHaveCount(1);
    await expect(applied).toContainText("Development");
    await expect(applied).toContainText("Replaces the project’s rule");
    await view.getByRole("button", { name: /^Not applied/ }).click();
    const notApplied = view.getByRole("list", { name: "Not applied" });
    await expect(
      ruleRow(notApplied, "review-notes").locator('[data-reason="replaced"]'),
    ).toHaveText("Replaced by the rule with the same key from Development.");
    await expect(
      ruleRow(notApplied, "pr-style").locator('[data-reason="switched_off"]'),
    ).toHaveText("Switched off by Development for its own runs.");

    await page.getByRole("button", { name: "Rules", exact: true }).click();
    await ruleRow(broader, "pr-style").getByRole("button", { name: "Switch back on" }).click();
    await expect(ruleRow(broader, "pr-style")).not.toContainText("Switched off for this team");
    await page.getByRole("button", { name: "Effective context", exact: true }).click();
    await expect(
      ruleRow(view.getByRole("region", { name: "Always", exact: true }), "pr-style"),
    ).toBeVisible();
  },
);

test("smoke/WP-38-rule-versions an agent's rule proposal applies only once a person approves it, and a rule rolls back to an earlier version", async ({
  page,
  platform,
  scratch,
  stub,
}) => {
  const { api, team, issue, runs, open } = await contextTeam(platform, scratch, stub, page, [
    {
      when: "Write down how we work",
      steps: [
        gremlet("rule_upsert", {
          owner_type: "team",
          team_id: "@team",
          key: "style",
          description: "How the team writes",
          load_mode: "always",
          body: "Write plainly.",
        }),
        { do: "say", text: "proposed" },
      ],
    },
  ]);
  const proposing = await issue("Write down how we work");
  await expect
    .poll(async () => (await runs(proposing))[0]?.state, { timeout: 30_000 })
    .toBe("ended");
  const [approval] = (await api(`/v1/approvals?issue=${proposing.id}&state=pending`)).items;
  expect(approval).toMatchObject({ gate: "context_change", requested_by_team_id: team.id });

  await open("Effective context");
  const view = page.getByRole("region", { name: "What Dot is told" });
  await expect(view.getByRole("region", { name: "Always", exact: true })).toBeVisible();
  await expect(ruleRow(view, "style")).toHaveCount(0);

  await page.getByRole("button", { name: "Rules", exact: true }).click();
  const own = page.getByRole("region", { name: "Rules Development owns" });
  await expect(own).toContainText("The team owns no rules yet.");
  const waiting = page.getByRole("region", { name: "Waiting for approval" });
  const card = waiting.locator('[data-request="approval"]');
  await expect(card).toContainText("Dot asks to change the rules");
  await expect(card.locator("[data-rule-change]")).toContainText("New rule style.");
  await expect(card.locator('[data-op="added"]')).toHaveText("+ Write plainly.");
  await card.getByRole("button", { name: "Approve" }).click();
  await expect(waiting).toBeHidden();
  await expect(ruleRow(own, "style")).toContainText("v1 ·");
  expect((await api(`/v1/approvals/${approval.id}`)).state).toBe("executed");

  await ruleRow(own, "style").getByRole("button").click();
  const editor = page.getByRole("dialog", { name: "Edit rule" });
  await editor.getByRole("textbox", { name: "Text" }).fill("Write plainly.\nShort sentences.");
  await editor.getByRole("button", { name: "Save rule" }).click();
  await expect(editor).toBeHidden();
  await expect(ruleRow(own, "style")).toContainText("v2 · You");

  await ruleRow(own, "style").getByRole("button").click();
  const versions = editor.getByRole("region", { name: "Versions" });
  await expect(versions.locator("[data-version]")).toHaveCount(2);
  await versions
    .locator('[data-version="1"]')
    .getByRole("button", { name: "Roll back to v1" })
    .click();
  await expect(versions.locator('[data-version="3"]')).toContainText("Restored from v1");
  await expect(versions.locator('[data-version="3"]')).toContainText("Current");
  await editor.getByRole("button", { name: "Cancel" }).click();

  const [stored] = (await api(`/v1/rules?team_id=${team.id}&kind=rule`)).items;
  expect(stored).toMatchObject({ key: "style", current_version: 3 });
  expect(stored.version).toMatchObject({ body: "Write plainly.", restored_from_version: 1 });
  await page.getByRole("button", { name: "Effective context", exact: true }).click();
  await expect(
    ruleRow(view.getByRole("region", { name: "Always", exact: true }), "style"),
  ).toContainText("Platform · v3");
});

acceptance(
  "US-20.2",
  "a person edits a memory entry on the team page, the next run reads the edit, and the change is versioned",
  async ({ page, platform, scratch, stub }) => {
    const { api, team, issue, runs, toolResults, open } = await contextTeam(
      platform,
      scratch,
      stub,
      page,
      [
        {
          when: "Read the CI notes",
          steps: [gremlet("memory_get", { key: "ci-notes" }), { do: "say", text: "read" }],
        },
        {
          when: "Note how CI behaves",
          steps: [
            gremlet("memory_write", {
              key: "ci-notes",
              description: "How CI behaves",
              body: "Rerun once.",
            }),
            { do: "say", text: "noted" },
          ],
        },
      ],
    );
    const noting = await issue("Note how CI behaves");
    await expect
      .poll(async () => (await runs(noting))[0]?.state, { timeout: 30_000 })
      .toBe("ended");

    await open("Memory");
    const entries = page.getByRole("list", { name: "Memory entries" });
    const entry = entries.locator('li[data-memory="ci-notes"]');
    await expect(entry).toContainText("Written by Dot in a run");
    await expect(page.getByTestId("memory-count")).toHaveText("1 of 200 entries");
    await entry.getByRole("button").click();
    const dialog = page.getByRole("dialog", { name: "Memory entry" });
    await expect(dialog.getByLabel("Body")).toHaveValue("Rerun once.");
    await dialog.getByLabel("Body").fill("Rerun once, then investigate.");
    await dialog.getByRole("button", { name: "Save", exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(entry).toContainText("v2");
    await expect(entry).toContainText("Written by a person");

    const reading = await issue("Read the CI notes");
    await expect
      .poll(async () => (await runs(reading))[0]?.state, { timeout: 30_000 })
      .toBe("ended");
    expect((await toolResults(reading)).join("\n")).toContain("Rerun once, then investigate.");

    await entry.getByRole("button").click();
    const versions = dialog.getByRole("region", { name: "Versions" });
    await expect(versions.locator('[data-version="2"]')).toContainText("Current");
    await versions.locator('[data-version="1"] summary').click();
    await expect(versions.locator('[data-version="1"]')).toContainText("Rerun once.");
    await expect(versions.locator('[data-version="1"]')).toContainText("the lead");
    const first = await api(`/v1/memory/ci-notes?team_id=${team.id}&version=1`);
    expect(first.version.body).toBe("Rerun once.");

    // CTX-12: an entry deleted from the team page itself comes back from the same page, and the
    // next run reads it live again.
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(dialog).toBeHidden();
    await entry.getByRole("button").click();
    await dialog.getByRole("button", { name: "Delete", exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(entries.locator('li[data-memory="ci-notes"]')).toHaveCount(0);

    await page.getByRole("button", { name: "Deleted (1)" }).click();
    const gone = page.getByRole("region", { name: "Deleted entries" });
    const dead = gone.locator('li[data-memory="ci-notes"]');
    await expect(dead).toContainText("How CI behaves");
    await dead.getByRole("button", { name: "Restore" }).click();
    await expect(entries.locator('li[data-memory="ci-notes"]')).toBeVisible();

    const again = await issue("Read the CI notes");
    await expect.poll(async () => (await runs(again))[0]?.state, { timeout: 30_000 }).toBe("ended");
    expect((await toolResults(again)).join("\n")).toContain("Rerun once, then investigate.");
  },
);

acceptance(
  "US-20.3",
  "team rules and memory are managed on the team page and through the toolset",
  async ({ page, platform, scratch, stub }) => {
    const { api, team, issue, runs, toolResults, open } = await contextTeam(
      platform,
      scratch,
      stub,
      page,
      [
        {
          when: "Tidy the memory",
          steps: [
            gremlet("rule_list", { team_id: "@team", kind: "rule" }),
            gremlet("memory_list", { team_id: "@team" }),
            gremlet("memory_delete", { key: "release-steps" }),
            { do: "say", text: "tidied" },
          ],
        },
      ],
    );
    await open("Rules");
    await page.getByRole("button", { name: "New rule" }).click();
    const editor = page.getByRole("dialog", { name: "New rule" });
    await editor.getByLabel("Key").fill("handback");
    await editor
      .getByRole("textbox", { name: "Description" })
      .fill("What to write when work is handed back");
    await editor.getByRole("radio", { name: /^Index/ }).check();
    await editor.getByLabel("Roles").fill("lead");
    await expect(editor.getByTestId("who-gets-this")).toContainText(
      "Dot · 1 of 2 agents in Development. Not Gasket.",
    );
    await editor.getByRole("textbox", { name: "Text" }).fill("Say what changed and what you ran.");
    await editor.getByRole("button", { name: "Save rule" }).click();
    const own = page.getByRole("region", { name: "Rules Development owns" });
    await expect(ruleRow(own, "handback")).toContainText("Index");
    await expect(ruleRow(own, "handback")).toContainText("to roles: lead");

    await page.getByRole("button", { name: "Memory", exact: true }).click();
    await page.getByRole("button", { name: "Add an entry" }).click();
    const dialog = page.getByRole("dialog", { name: "New memory entry" });
    await dialog.getByLabel("Key").fill("release-steps");
    await dialog.getByRole("textbox", { name: "Description" }).fill("What a release needs");
    await dialog.getByLabel("Body").fill("Tag, then publish.");
    await dialog.getByLabel("Always in the lead’s system text").check();
    await dialog.getByRole("button", { name: "Save", exact: true }).click();
    const entries = page.getByRole("list", { name: "Memory entries" });
    await expect(entries.locator('li[data-memory="release-steps"]')).toContainText("always");

    const tidy = await issue("Tidy the memory");
    await expect.poll(async () => (await runs(tidy))[0]?.state, { timeout: 30_000 }).toBe("ended");
    const results = (await toolResults(tidy)).join("\n");
    expect(results).toContain("handback");
    expect(results).toContain("release-steps");

    await page.reload();
    await page.getByRole("button", { name: "Memory", exact: true }).click();
    await expect(page.getByText("Nothing yet. The lead adds entries as it learns.")).toBeVisible();
    await page.getByRole("button", { name: "Deleted (1)" }).click();
    const deleted = page.getByRole("region", { name: "Deleted entries" });
    await deleted
      .locator('li[data-memory="release-steps"]')
      .getByRole("button", { name: "Restore" })
      .click();
    await expect(entries.locator('li[data-memory="release-steps"]')).toBeVisible();
    expect((await api(`/v1/memory?team_id=${team.id}`)).items.map(({ key }) => key)).toEqual([
      "release-steps",
    ]);

    await page.getByRole("button", { name: "Rules", exact: true }).click();
    await ruleRow(own, "handback").getByRole("button").click();
    await page
      .getByRole("dialog", { name: "Edit rule" })
      .getByRole("button", { name: "Archive" })
      .click();
    await expect(ruleRow(own, "handback")).toContainText("Archived");
  },
);

acceptance(
  "US-20.4",
  "a compaction is recorded with the sizes the harness reported, raises the run's count, and shows in the lead's full session",
  async ({ page, platform, stub, scratch }) => {
    test.setTimeout(120_000);
    const api = await platform.setup();
    const { team } = await startRunWorker({ platform, api, stub, scratch }, [
      {
        when: "Fill the context",
        steps: [
          { do: "say", text: "before-compaction-mark" },
          { do: "tool", name: "shell", input: { command: "sleep 3" } },
          { do: "compact" },
          { do: "say", text: "after-compaction-mark" },
        ],
      },
    ]);
    const issue = await createIssue(api, { title: "Fill the context", assignee_team_id: team.id });
    const session = () => api(`/v1/issues/${issue.id}/session`);
    await signIn(page, platform);
    await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
    const log = page.getByRole("log", { name: "Conversation" });
    await expect(log.getByText("before-compaction-mark", { exact: true })).toBeVisible({
      timeout: 60_000,
    });
    await expect(log.getByText("after-compaction-mark", { exact: true })).toBeVisible({
      timeout: 60_000,
    });
    const compacted = async () =>
      (await api(`/v1/issues/${issue.id}/transcript?limit=200`)).items.filter(
        (event) => event.kind === "compaction",
      );
    await expect.poll(async () => (await compacted()).length).toBe(1);
    const { tokens_before: before, tokens_after: after } = (await compacted())[0].payload;
    expect(before).toBeGreaterThan(after);
    expect(after).toBeGreaterThanOrEqual(0);
    await expect.poll(async () => (await session()).runs[0].compactions).toBe(1);
    await expect(log.locator("[data-run-compactions]")).toHaveText("1 compaction");

    await page.getByRole("button", { name: "Session", exact: true }).click();
    const pane = page.getByRole("complementary", { name: "Issue context" });
    await pane.getByRole("button", { name: "1 compaction" }).click();
    await expect(pane.getByRole("radio", { name: /Rivet/ })).toBeChecked();
    const line = log.locator("[data-compaction]");
    await expect(line).toHaveCount(1);
    await expect(line).toContainText("The conversation was compacted");
    const sizes = new Intl.NumberFormat("en");
    await expect(line).toContainText(`${sizes.format(before)} → ${sizes.format(after)} tokens`);
    const top = async (locator) => (await locator.boundingBox()).y;
    expect(await top(log.getByText("before-compaction-mark", { exact: true }))).toBeLessThan(
      await top(line),
    );
    expect(await top(line)).toBeLessThan(
      await top(log.getByText("after-compaction-mark", { exact: true })),
    );
  },
);

acceptance(
  "US-20.6",
  "a team's compaction threshold is set on its page, refused below the minimum, and cleared back to the harness's own",
  async ({ page, platform }) => {
    const api = await platform.setup();
    const project = await api("/v1/projects", {
      method: "POST",
      status: 201,
      data: { name: "Shop", key: "SHOP" },
    });
    const team = await api("/v1/teams", {
      method: "POST",
      status: 201,
      data: {
        project_id: project.id,
        name: "Core team",
        harness: "codex",
        lead: { name: "Rivet", role_description: "Core team lead" },
      },
    });
    await signIn(page, platform);
    await page.goto(`${platform.origin}/teams/${team.id}`);
    await page.getByRole("main").getByRole("tab", { name: "Settings", exact: true }).click();
    const block = page.locator("[data-compaction]");
    await expect(block).toContainText("Compact the context at");
    await expect(block.locator("[data-compaction-source=default]")).toContainText(
      "The harness’s own",
    );

    await block.getByLabel("Tokens").fill("29999");
    await block.getByRole("button", { name: "Set threshold" }).click();
    await expect(block.getByRole("alert")).toHaveText(
      "The least it can be is 30,000 tokens: below that, a harness compacts before every request.",
    );
    expect((await api(`/v1/teams/${team.id}`)).settings.compaction).toBeUndefined();

    await block.getByLabel("Tokens").fill("45000");
    await block.getByRole("button", { name: "Set threshold" }).click();
    await expect(block.locator("[data-compaction-source=set]")).toContainText("45,000 tokens");
    await expect
      .poll(async () => (await api(`/v1/teams/${team.id}`)).settings.compaction?.threshold_tokens)
      .toBe(45_000);
    await page.reload();
    await page.getByRole("main").getByRole("tab", { name: "Settings", exact: true }).click();
    await expect(page.locator("[data-compaction-source=set]")).toContainText("45,000 tokens");

    await page.getByRole("button", { name: "Use the harness’s own" }).click();
    await expect(page.locator("[data-compaction-source=default]")).toBeVisible();
    await expect
      .poll(async () => (await api(`/v1/teams/${team.id}`)).settings.compaction?.threshold_tokens)
      .toBeNull();
  },
);

acceptance(
  "US-21.1",
  "the inbox lists an ask, a failed run and a mention, and a read mark follows its member to every client and no one else",
  async ({ browser, page, platform, stub, scratch }) => {
    test.setTimeout(240_000);
    const api = await platform.setup();
    const organization = await api("/v1/organization");
    const owner = (await api("/v1/members")).items.find((member) => member.role === "owner");
    const member = await platform.addMember(organization.id);
    const { team } = await startRunWorker({ platform, api, stub, scratch }, [
      {
        when: "Tune the cache",
        steps: [
          gremlet("comment_add", {
            issue: "SHOP-1",
            body: "Both of you, look at the eviction numbers.",
            mentions: [owner.id, member.memberId],
          }),
          gremlet("ask_question", {
            prompt: "Which eviction policy?",
            options: [
              { label: "LRU", effect: "Evicts the least recently used entry" },
              { label: "LFU", effect: "Evicts the least frequently used entry" },
            ],
          }),
          { do: "say", text: "asked" },
        ],
      },
      {
        when: "Port the parser",
        steps: [
          gremlet("run_report", { outcome: "failed", note: "The grammar is ambiguous" }),
          { do: "say", text: "cannot" },
        ],
      },
    ]);
    const cache = await createIssue(api, { title: "Tune the cache", assignee_team_id: team.id });
    const parser = await createIssue(api, { title: "Port the parser", assignee_team_id: team.id });
    for (const issue of [cache, parser]) {
      await expect
        .poll(async () => (await runs(api, issue))[0]?.state, { timeout: 60_000 })
        .toBe("ended");
    }

    await signIn(page, platform);
    const other = await browser.newContext();
    const second = await other.newPage();
    await signIn(second, platform);
    const theirs = await browser.newContext();
    const memberPage = await theirs.newPage();
    await signIn(memberPage, platform, member);

    const cards = (client) => ({
      ask: client.getByRole("list", { name: "Needs you" }).locator('[data-notification="ask"]'),
      failed: client
        .getByRole("list", { name: "Needs you" })
        .locator('[data-notification="run_failed"]'),
      mention: client.locator('[data-notification="mention"]'),
    });
    for (const client of [page, second]) {
      await client.goto(`${platform.origin}/inbox`);
      await expect(cards(client).ask).toContainText("Which eviction policy?");
      await expect(cards(client).failed).toContainText("A run failed");
      await expect(cards(client).failed).toContainText(parser.key);
      await client
        .getByRole("navigation", { name: "Inbox lists" })
        .getByRole("link", { name: /^Updates/ })
        .click();
      await expect(cards(client).mention).toContainText(
        "Both of you, look at the eviction numbers.",
      );
      await expect(cards(client).mention).toHaveAttribute("data-unread", "true");
    }
    await memberPage.goto(`${platform.origin}/inbox?tab=updates`);
    await expect(cards(memberPage).mention).toHaveAttribute("data-unread", "true");
    const memberCount = () =>
      memberPage.evaluate(
        async (org) =>
          (
            await fetch("/v1/notifications/count", { headers: { "Gremlet-Organization": org } })
          ).json(),
        organization.id,
      );
    const before = await memberCount();

    await cards(page).mention.getByRole("button", { name: "Mark as read" }).click();
    await expect(cards(page).mention).not.toHaveAttribute("data-unread", /.*/);
    await expect(cards(second).mention).not.toHaveAttribute("data-unread", /.*/, {
      timeout: 10_000,
    });
    await second.reload();
    await expect(cards(second).mention).not.toHaveAttribute("data-unread", /.*/);

    await expect(cards(memberPage).mention).toHaveAttribute("data-unread", "true");
    await memberPage.reload();
    await expect(cards(memberPage).mention).toHaveAttribute("data-unread", "true");
    expect(await memberCount()).toEqual(before);

    await cards(second).mention.getByRole("button", { name: "Mark as unread" }).click();
    await expect(cards(page).mention).toHaveAttribute("data-unread", "true", { timeout: 10_000 });
    expect(await memberCount()).toEqual(before);
    await other.close();
    await theirs.close();
  },
);

// Every surface WEB-2 lists, reached from the shell and read for what only it shows: the
// sidebar's teams under their projects in reporting order, the issue's conversation,
// deliverables and changes, and the workspace terminal opened beside a live run.
acceptance(
  "US-21.4",
  "every surface the shell lists opens with its own content, teams sit under their projects in reporting order, and the workspace terminal connects",
  async ({ page, platform, stub, scratch }) => {
    test.setTimeout(300_000);
    const api = await platform.setup();
    const git = (cwd, ...args) =>
      execFileSync("/usr/bin/git", args, {
        cwd,
        env: {
          PATH: "/usr/bin:/bin",
          GIT_AUTHOR_NAME: "Seed",
          GIT_AUTHOR_EMAIL: "seed@example.invalid",
          GIT_COMMITTER_NAME: "Seed",
          GIT_COMMITTER_EMAIL: "seed@example.invalid",
        },
      });
    const origin = resolve(scratch, "origin.git");
    const seed = resolve(scratch, "seed");
    await mkdir(seed, { recursive: true });
    git(scratch, "init", "--quiet", "--bare", "-b", "main", origin);
    git(seed, "init", "--quiet", "-b", "main");
    await writeFile(resolve(seed, "retry.ts"), "const max = 3;\n");
    git(seed, "add", "retry.ts");
    git(seed, "commit", "--quiet", "-m", "Start");
    git(seed, "push", "--quiet", origin, "main");

    // The first run raises the retry cap and reports it; the run a comment starts holds the
    // workspace open, so the terminal has a live run to open onto.
    const script = resolve(scratch, "walk-script.json");
    await writeFile(
      script,
      JSON.stringify({
        lead: [
          {
            when: "Hold the workspace open",
            steps: [
              { do: "say", text: "walk-hold-mark" },
              { do: "tool", name: "shell", input: { command: "sleep 120" } },
            ],
          },
          {
            when: "",
            steps: [
              {
                do: "tool",
                name: "shell",
                input: {
                  command:
                    "printf 'const max = 5;\\n' > retry.ts && git add retry.ts && git -c user.name=Rivet -c user.email=rivet@example.invalid commit --quiet -m 'Raise the retry cap'",
                },
              },
              { do: "say", text: "walk-run-mark" },
            ],
          },
        ],
        subagents: [],
      }),
    );
    await api("/v1/organization/keys", {
      method: "POST",
      data: { harness: "codex", api_key: "e2e-not-a-real-key" },
    });
    const workerId = await pairWorker(platform, api, "walker");
    platform.worker("walker").run("--stub-harness", stub.program, "--stub-script", script);
    await expect
      .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === workerId)?.status)
      .toBe("online");

    const create = (path, data) => api(path, { method: "POST", status: 201, data });
    const project = await create("/v1/projects", {
      name: "Atlas",
      key: "ATL",
      repository: { provider: "git", remote_url: `file://${origin}`, default_branch: "main" },
    });
    const editorial = await create("/v1/projects", { name: "Editorial", key: "EDIT" });
    const management = await create("/v1/teams", {
      project_id: project.id,
      name: "Management",
      harness: "codex",
      lead: { name: "Morgan", role_description: "Manages the project." },
    });
    const development = await create("/v1/teams", {
      project_id: project.id,
      name: "Development",
      harness: "codex",
      repo_access: "write",
      parent_team_id: management.id,
      lead: { name: "Pip", role_description: "Leads the work." },
    });
    const writing = await create("/v1/teams", {
      project_id: editorial.id,
      name: "Writing",
      harness: "codex",
      lead: { name: "Ink", role_description: "Writes." },
    });
    const issue = await createIssue(api, {
      title: "Walk the shell",
      assignee_team_id: development.id,
    });
    await expect
      .poll(async () => (await api(`/v1/issues/${issue.id}/changes`)).run_id, { timeout: 90_000 })
      .not.toBeNull();
    await create(`/v1/issues/${issue.id}/deliverables`, {
      kind: "link",
      title: "Retry cap raised",
      url: "https://example.test/retry",
    });
    await create(`/v1/issues/${issue.id}/comments`, { body: "Hold the workspace open." });
    await expect.poll(async () => (await runs(api, issue)).length, { timeout: 60_000 }).toBe(2);

    await signIn(page, platform);
    const sidebar = page.getByRole("navigation", { name: "Workspace navigation" });

    // A surface is reachable from the shell when its own sidebar entry opens it and it shows
    // the heading that is its alone.
    async function open(label, path, heading) {
      await sidebar.getByRole("link", { name: label, exact: true }).click();
      await expect(page).toHaveURL(`${platform.origin}${path}`);
      const main = page.getByRole("main");
      await expect(main.getByRole("heading", { name: heading, level: 1 })).toBeVisible();
      return main;
    }

    const inbox = await open("Inbox", "/inbox", "Inbox");
    const lists = inbox.getByRole("navigation", { name: "Inbox lists" });
    await expect(lists.getByRole("link", { name: /^Needs you/ })).toBeVisible();
    await expect(lists.getByRole("link", { name: /^Updates/ })).toBeVisible();
    await expect(inbox.getByRole("region", { name: "Needs you" })).toBeVisible();

    const issues = await open("Issues", "/issues", "Issues");
    const row = issues.locator(`[data-issue-row="${issue.id}"]`);
    await expect(row).toHaveText("Walk the shell");

    await row.click();
    await expect(page).toHaveURL(`${platform.origin}/issues?issue=${issue.key}`);
    const log = page.getByRole("log", { name: "Conversation" });
    await expect(log.getByText("walk-run-mark", { exact: true })).toBeVisible({ timeout: 60_000 });
    await expect(log.getByText("walk-hold-mark", { exact: true })).toBeVisible({
      timeout: 60_000,
    });

    await page.getByRole("button", { name: "Terminal", exact: true }).click();
    await expect(page).toHaveURL(`${platform.origin}/issues?issue=${issue.key}&pane=terminal`);
    const pane = page.getByRole("complementary", { name: "Issue context" });
    await expect(pane.getByRole("tab", { name: "Terminal" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await pane.getByRole("button", { name: "Open a terminal" }).click();
    await expect(pane.getByRole("button", { name: "Close", exact: true })).toBeVisible({
      timeout: 20_000,
    });
    const screen = pane.getByRole("log", { name: `Terminal in the workspace of ${issue.key}` });
    await expect(async () => {
      await screen.click();
      await page.keyboard.type("echo walk-$((40+2))\n");
      await expect(screen).toContainText("walk-42", { timeout: 3_000 });
    }).toPass({ timeout: 30_000 });

    await page.getByRole("tab", { name: /^Deliverables/ }).click();
    await expect(
      page.locator('[data-deliverables="list"]').locator("[data-deliverable]").first(),
    ).toContainText("Retry cap raised");

    await page.getByRole("tab", { name: /^Changes/ }).click();
    await expect(page.locator('[data-changes-state="report"]')).toBeVisible();
    await expect(page.getByText(/^As of the report at/)).toBeVisible();
    await page.getByRole("button", { name: /retry\.ts/ }).click();
    await expect(page.locator("[data-diff-line=del] [data-diff-text]")).toHaveText([
      "const max = 3;",
    ]);
    await expect(page.locator("[data-diff-line=add] [data-diff-text]")).toHaveText([
      "const max = 5;",
    ]);

    const teams = await open("Teams", "/teams", "Teams");
    await teams.getByRole("link", { name: new RegExp(`^${development.name}`) }).click();
    await expect(page).toHaveURL(`${platform.origin}/teams/${development.id}`);
    const team = page.getByRole("main");
    await expect(team.getByRole("heading", { name: development.name, level: 1 })).toBeVisible();
    const sections = team.getByRole("tablist", { name: "Team sections" });
    await sections.getByRole("tab", { name: "Chat" }).click();
    const chat = team.getByRole("tabpanel", { name: "Chat" });
    await expect(
      chat.getByRole("navigation", { name: `${development.name} issues` }),
    ).toBeVisible();
    await expect(chat.getByRole("textbox", { name: "Message" })).toBeVisible();
    await sections.getByRole("tab", { name: "Roster" }).click();
    await expect(team.getByRole("heading", { name: "Agents" })).toBeVisible();
    await expect(team.getByRole("button", { name: "Add subagent" })).toBeVisible();
    await expect(team.getByText(development.agents[0].name, { exact: true }).first()).toBeVisible();
    // WEB-2: the roster is edited from the shell, not only read.
    const roster = team.getByRole("tabpanel", { name: "Roster" });
    await roster.getByRole("button", { name: "Add subagent" }).click();
    await roster.getByLabel("Name", { exact: true }).fill("Quill");
    await roster.getByLabel("Role", { exact: true }).fill("Reads the drafts");
    await roster.getByRole("button", { name: "Save agent" }).click();
    await expect(roster.getByText("Quill", { exact: true }).first()).toBeVisible({
      timeout: 30_000,
    });
    const agents = (await api(`/v1/teams/${development.id}`)).agents;
    expect(agents.map((agent) => agent.name)).toContain("Quill");
    expect(agents.find((agent) => agent.name === "Quill")?.role_description).toBe(
      "Reads the drafts",
    );
    await sections.getByRole("tab", { name: "Settings" }).click();
    await expect(team.getByRole("heading", { name: "Team settings" })).toBeVisible();
    await expect(team.getByLabel("Team name", { exact: true })).toHaveValue(development.name);

    const workers = await open("Workers", "/workers", "Workers");
    await expect(workers.getByRole("link", { name: /Your personal worker/ })).toBeVisible();

    const projects = await open("Projects", "/projects", "Projects");
    await projects.getByRole("link", { name: project.name, exact: true }).click();
    await expect(page).toHaveURL(`${platform.origin}/projects/${project.id}`);
    const overview = page.getByRole("main");
    await expect(overview.getByRole("heading", { name: project.name, level: 1 })).toBeVisible();
    const tabs = overview.getByRole("tablist", { name: "Project sections" });
    await expect(overview.locator("[data-team-tree]")).toContainText(management.name);
    await tabs.getByRole("tab", { name: "Teams" }).click();
    await overview.getByRole("button", { name: "Hire a team", exact: true }).click();
    const hire = page.getByRole("dialog", { name: `Hire into ${project.name}` });
    await expect(hire.getByText(`The new team reports to you.`)).toBeVisible();
    await hire.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(hire).toHaveCount(0);
    await tabs.getByRole("tab", { name: "Issues" }).click();
    await expect(overview.locator("[data-project-issues]")).toContainText("Walk the shell");
    await tabs.getByRole("tab", { name: "Context" }).click();
    await expect(overview.locator("[data-project-context]")).toBeVisible();
    await tabs.getByRole("tab", { name: "Settings" }).click();
    await expect(
      overview.getByRole("heading", { name: `Hiring into ${project.name}` }),
    ).toBeVisible();

    const usage = await open("Usage", "/usage", "Usage and budgets");
    await expect(usage.getByRole("tablist", { name: "Period" })).toBeVisible();
    await expect(usage.getByRole("region", { name: "Budgets", exact: true })).toBeVisible();

    const settings = await open("Settings", "/settings", "Settings");
    await expect(
      settings.getByRole("navigation", { name: "Settings sections" }).getByRole("link", {
        name: "Security",
        exact: true,
      }),
    ).toBeVisible();
    await expect(
      settings.getByRole("heading", { name: "Organization secrets", exact: true }),
    ).toBeVisible();

    // The sidebar groups the teams under their project, and within a project they follow the
    // line the teams report on: the managing team above the team it manages.
    const atlas = sidebar.locator(`[id="sidebar-${project.id}"]`);
    await expect(atlas.getByRole("link")).toHaveText([management.name, development.name]);
    await expect(atlas.getByRole("link", { name: development.name, exact: true })).toHaveAttribute(
      "href",
      `/teams/${development.id}`,
    );
    await expect(sidebar.locator(`[id="sidebar-${editorial.id}"]`).getByRole("link")).toHaveText([
      writing.name,
    ]);
  },
);

acceptance(
  "US-18.7",
  "the read-only org chart shows on-demand teams, each managing team's maximums and ceiling in use, and each branch's budget and open issues",
  async ({ page, platform, stub, scratch }) => {
    test.setTimeout(180_000);
    const api = await platform.setup();
    const create = (path, data) => api(path, { method: "POST", status: 201, data });
    const { project, workerId } = await startRunWorker({ platform, api, stub, scratch }, [
      {
        when: "Plan the release",
        steps: [
          gremlet("hire_draft", {
            child_key: "development",
            budgets: [{ metric: "runs", period: "week", limit: 3 }],
          }),
          gremlet("hire_submit", { hire_request_id: "{{last_id}}" }),
          { do: "say", text: "hired a second development team" },
        ],
      },
    ]);
    await api("/v1/organization/keys", {
      method: "POST",
      data: { harness: "claude_code", api_key: "e2e-not-a-real-key" },
    });
    await acknowledge(api, workerId, "oh_my_pi", "openai-codex");
    const { end } = await signInOnWorker(platform, api, workerId, "oh_my_pi", "openai-codex");
    expect(end).toEqual({ closed: true, exit_code: 0 });
    const preview = await api("/v1/templates/gremlet/instantiate-preview", {
      method: "POST",
      data: { project_id: project.id },
    });
    await api("/v1/templates/gremlet/instantiate", {
      method: "POST",
      data: { project_id: project.id, preview_hash: preview.hash },
    });
    const teams = async () => (await api(`/v1/teams?project_id=${project.id}`)).items;
    const management = (await teams()).find((team) => team.name === "Management");
    const development = (await teams()).find((team) => team.name === "Development");
    await create("/v1/holds", { team_id: development.id });
    await api("/v1/hiring-policies", {
      method: "POST",
      data: {
        mode: "automatic",
        max_on_demand_teams: 2,
        max_hires_per_period: 4,
        hires_period: "week",
        max_depth: 3,
      },
    });
    const runsBudget = (scope, limit) => ({ ...scope, metric: "runs", period: "week", limit });
    await api("/v1/budgets", { method: "POST", data: runsBudget({ project_id: project.id }, 40) });
    await api("/v1/budgets", {
      method: "POST",
      data: runsBudget({ subtree_team_id: management.id }, 20),
    });
    await api("/v1/budgets", {
      method: "POST",
      data: runsBudget({ team_id: management.id, carve: true }, 6),
    });
    await api("/v1/budgets", {
      method: "POST",
      data: runsBudget({ team_id: development.id, carve: true }, 8),
    });
    await createIssue(api, { title: "Wire the chart", assignee_team_id: development.id });
    await createIssue(api, { title: "Check the numbers", assignee_team_id: development.id });
    const planning = await createIssue(api, {
      title: "Plan the release",
      assignee_team_id: management.id,
    });
    await expect
      .poll(async () => (await runs(api, planning))[0]?.state, { timeout: 60_000 })
      .toBe("ended");
    const [hire] = (await api(`/v1/hires?team_id=${management.id}`)).items;
    expect(hire).toMatchObject({ child_key: "development", requested_by_agent: "lead" });
    const hired = (await teams()).find((team) => team.id === hire.created_team_id);
    expect(hired).toMatchObject({ origin: "on_demand", parent_team_id: management.id });

    const budgets = (await api("/v1/budgets")).items;
    const open = (await api(`/v1/issues?project_id=${project.id}&status_type=open&limit=200`))
      .items;
    const effective = await api(`/v1/teams/${management.id}/hiring-policy`);
    const template = await api("/v1/templates/gremlet?version=1");
    const children = (await teams()).filter((team) => team.parent_team_id === management.id);
    const held = (team) =>
      budgets.find((budget) => budget.scope === "team" && budget.scope_id === team.id);
    const issuesOf = (team) => open.filter((issue) => issue.assignee_team_id === team.id);
    const ceiling = budgets.find(
      (budget) => budget.scope === "subtree" && budget.scope_id === management.id,
    );
    expect((await runs(api, planning)).length).toBe(1);
    expect(held(management)).toMatchObject({ limit: 6, used: 1 });
    expect(held(development)).toMatchObject({ limit: 8, used: 0 });
    expect(held(hired)).toMatchObject({ limit: 3, used: 0 });
    expect(ceiling).toMatchObject({ limit: 20, used: 1, carved: { count: 2, sum_of_limits: 11 } });
    expect(issuesOf(management).map((issue) => issue.key)).toEqual([planning.key]);
    expect(issuesOf(development)).toHaveLength(2);
    expect(effective.counts).toMatchObject({ on_demand_teams: 1, hires_in_period: 1, depth: 0 });

    await signIn(page, platform);
    await page.goto(`${platform.origin}/projects/${project.id}`);
    const tree = page.getByRole("main").locator("[data-team-tree]");
    // Two teams of one kind share a name here, so a node is found by the team it opens.
    const node = (team) =>
      tree.locator("[data-team-node]").filter({ has: page.locator(`a[href="/teams/${team.id}"]`) });
    const carved = (budget) => `${budget.used} used of ${budget.limit} runs carved a week`;
    const [range] = template.version.children;
    const maximums =
      `Maximums: development ${children.length} of ${range.max_total}` +
      ` · on demand ${effective.counts.on_demand_teams} of ${effective.max_on_demand_teams.value}` +
      ` · hires ${effective.counts.hires_in_period} of ${effective.max_hires_per_period.value.count} a week` +
      ` · depth ${effective.counts.depth} of ${effective.max_depth.value}`;
    const ceilingText =
      `Ceiling: its own, ${ceiling.used} used of ${ceiling.limit} runs a week` +
      ` · ${ceiling.carved.sum_of_limits} runs carved` +
      ` · ${ceiling.limit - ceiling.carved.sum_of_limits} runs left to carve`;

    await expect(node(hired).getByText("On demand", { exact: true })).toBeVisible();
    await expect(node(development).getByText("On demand", { exact: true })).toHaveCount(0);
    await expect(node(management).locator("[data-team-budget]")).toHaveText(
      carved(held(management)),
    );
    await expect(node(development).locator("[data-team-budget]")).toHaveText(
      carved(held(development)),
    );
    await expect(node(hired).locator("[data-team-budget]")).toHaveText(carved(held(hired)));
    await expect(node(management).locator("[data-team-maximums]")).toHaveText(maximums);
    await expect(node(management).locator("[data-team-ceiling]")).toHaveText(ceilingText);
    await expect(
      node(development).locator("[data-team-maximums], [data-team-ceiling]"),
    ).toHaveCount(0);
    await expect(node(management).locator("[data-current-issue]")).toHaveText(
      `${planning.key}${planning.title}`,
    );
    await expect(node(development).locator("[data-current-issue]")).toContainText(
      `+${issuesOf(development).length - 1}`,
    );

    const below = children.map(held);
    const needs = children.filter((team) =>
      issuesOf(team).some((issue) => issue.status === "needs_you"),
    ).length;
    const branch = tree
      .locator("li")
      .filter({ has: page.locator('[data-team-node="Management"]') })
      .last();
    const fold = branch.getByRole("button", { name: /^2 teams/ });
    await fold.click();
    await expect(fold).toHaveText(
      [
        `${children.length} teams`,
        ...(needs ? [`${needs} need${needs === 1 ? "s" : ""} you`] : []),
        `${children.reduce((sum, team) => sum + issuesOf(team).length, 0)} open issues`,
        carved({
          used: below.reduce((sum, budget) => sum + budget.used, 0),
          limit: below.reduce((sum, budget) => sum + budget.limit, 0),
        }),
      ].join(" · "),
    );

    await page.goto(`${platform.origin}/projects`);
    const chart = page.getByRole("main");
    await expect(chart.locator("[data-team-ceiling]")).toHaveText(ceilingText);
    await expect(chart.locator("[data-team-maximums]")).toHaveText(maximums);
  },
);

acceptance(
  "US-27.2",
  "signs in from the browser and follows and steers a live run from the CLI",
  checkMemberCli,
);

acceptance(
  "US-28.2",
  "the pinned 1.0 worker pairs, finishes work and checkpoints on the 1.1 platform",
  checkPreviousWorker,
);

acceptance(
  "US-13.3",
  "the issue shows the full session of the lead and every subagent across all runs, with each run's trigger, duration, usage and outcome",
  async ({ page, platform, scratch, stub }) => {
    test.setTimeout(180_000);
    const { api, team, issue, runs } = await stubTeam(
      platform,
      scratch,
      stub,
      "claude_code",
      [
        {
          when: "Review the cache",
          steps: [
            { do: "say", text: "lead-first-run-mark" },
            { do: "subagent", handle: "qa", task: "Probe the cache" },
            { do: "say", text: "lead-first-run-done" },
          ],
        },
        {
          when: "Second look",
          steps: [
            { do: "subagent", handle: "qa", task: "Probe it again" },
            { do: "say", text: "lead-second-run-done" },
          ],
        },
      ],
      [{ when: "Probe", steps: [{ do: "say", text: "qa-found-it-mark" }] }],
    );
    await api(`/v1/teams/${team.id}/agents`, {
      method: "POST",
      status: 201,
      data: { name: "Gasket", handle: "qa", role_description: "Tries to break it" },
    });
    const review = await issue("Review the cache");
    await expect
      .poll(async () => (await runs(review))[0]?.outcome ?? null, { timeout: 60_000 })
      .toBe("finished");
    await api(`/v1/issues/${review.id}/comments`, {
      method: "POST",
      status: 201,
      data: { body: "Second look please.", delivery: "trigger" },
    });
    await expect
      .poll(async () => (await runs(review)).map(({ outcome }) => outcome ?? null), {
        timeout: 60_000,
      })
      .toEqual(["finished", "finished"]);

    await signIn(page, platform);
    await page.goto(`${platform.origin}/issues?issue=${review.key}`);
    await page.reload();
    const log = page.getByRole("log", { name: "Conversation" });
    await expect(log.getByText("lead-second-run-done", { exact: true })).toBeVisible({
      timeout: 30_000,
    });
    const first = log.locator('[data-run="1"]');
    const second = log.locator('[data-run="2"]');
    await expect(first).toContainText("started by assignment");
    await expect(second).toContainText("started by a comment");
    for (const header of [first, second]) {
      await expect(header).toContainText("Finished");
      await expect(header).toContainText(/\d+s|\d+m/);
      await expect(header).toContainText(/[\d,]+ tokens/);
    }
    await expect(log.getByText("lead-first-run-mark", { exact: true })).toBeVisible();
    await expect(log.getByText("qa-found-it-mark")).toHaveCount(2);
    await expect(log.getByText("Gasket").first()).toBeVisible();
    await expect(log.getByText("Dot").first()).toBeVisible();
  },
);

const pixel = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64",
);

acceptance(
  "US-14.3",
  "both people's comments show their authors, a mention of a member notifies them, and an image attached to a comment shows in place",
  async ({ browser, page, platform }) => {
    test.setTimeout(150_000);
    const api = await platform.setup();
    const organization = await api("/v1/organization");
    const member = await platform.addMember(organization.id);
    const project = await api("/v1/projects", {
      method: "POST",
      status: 201,
      data: { name: "Shop", key: "SHOP" },
    });
    const issue = await createIssue(api, { title: "Layout bug", project_id: project.id });
    await signIn(page, platform);
    await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
    await page
      .getByLabel("Attach files")
      .setInputFiles({ name: "screen.png", mimeType: "image/png", buffer: pixel });
    await expect(page.getByRole("list", { name: "Files to attach" })).toContainText("screen.png");
    await page.getByRole("textbox", { name: "Message" }).fill("The header overlaps here.");
    await page.getByRole("button", { name: "Send", exact: true }).click();
    const log = page.getByRole("log", { name: "Conversation" });
    const image = log.getByRole("img", { name: "screen.png" });
    await expect(image).toBeVisible();
    expect(await image.evaluate((img) => img.naturalWidth)).toBe(1);
    const [comment] = (await api(`/v1/issues/${issue.id}/comments`)).items;
    const { items } = await api(`/v1/issues/${issue.id}/attachments`);
    expect(items).toMatchObject([
      { comment_id: comment.id, filename: "screen.png", media_type: "image/png" },
    ]);

    const context = await browser.newContext();
    const other = await context.newPage();
    await signIn(other, platform, member);
    await other.goto(`${platform.origin}/issues?issue=${issue.key}`);
    await other.getByRole("textbox", { name: "Message" }).fill("I see it too.");
    await other.getByRole("button", { name: "Send", exact: true }).click();
    await expect(other.getByRole("log").getByRole("img", { name: "screen.png" })).toBeVisible();
    await expect(log.getByRole("article", { name: "Acceptance Member" })).toContainText(
      "I see it too.",
    );
    await expect(log.getByRole("article", { name: "You" })).toContainText(
      "The header overlaps here.",
    );

    await api(`/v1/issues/${issue.id}/comments`, {
      method: "POST",
      status: 201,
      data: {
        body: "Can you look at the eviction numbers?",
        delivery: "queue",
        mentions: [member.memberId],
      },
    });
    await other.goto(`${platform.origin}/inbox?tab=updates`);
    const mention = other
      .getByRole("list", { name: "Updates" })
      .locator('[data-notification="mention"]');
    await expect(mention).toContainText("Mentioned: Can you look at the eviction numbers?");
    await expect(mention).toContainText(issue.key);
    await mention.getByRole("link").first().click();
    await expect(other).toHaveURL(new RegExp(issue.key));
    await expect(other.getByRole("log")).toContainText("Can you look at the eviction numbers?");
    await context.close();
  },
);

acceptance(
  "US-22.1",
  "the move's preflight names a target without a credential for the team's harness and blocks until the organization's key is set",
  async ({ page, platform, scratch, stub }) => {
    test.setTimeout(180_000);
    const api = await platform.setup();
    const script = resolve(scratch, "script.json");
    await writeFile(script, JSON.stringify({ lead: [], subagents: [] }));
    const ids = [];
    for (const name of ["here", "there"]) {
      ids.push(await pairWorker(platform, api, name));
      platform.worker(name).run("--stub-harness", stub.program, "--stub-script", script);
    }
    await expect
      .poll(
        async () => (await api("/v1/workers")).items.filter((w) => w.status === "online").length,
      )
      .toBe(2);
    const project = await api("/v1/projects", {
      method: "POST",
      status: 201,
      data: { name: "Shop", key: "SHOP" },
    });
    const team = await api("/v1/teams", {
      method: "POST",
      status: 201,
      data: {
        project_id: project.id,
        name: "Core team",
        harness: "claude_code",
        lead: { name: "Rivet", role_description: "Core team lead" },
      },
    });
    const issue = await createIssue(api, {
      title: "Waits for a login",
      project_id: project.id,
      assignee_team_id: team.id,
    });

    await signIn(page, platform);
    await page.goto(`${platform.origin}/teams/${team.id}?tab=settings`);
    await page.locator("[data-move-open]").click();
    const dialog = page.locator("[data-move-dialog]");
    await dialog.getByLabel("Move to").selectOption(`worker:${ids[1]}`);
    const target = (await api("/v1/workers")).items.find((worker) => worker.id === ids[1]);
    const blocker = dialog.locator('[data-cause="credential_missing"]');
    await expect(blocker).toBeVisible();
    await expect(blocker).toContainText("claude_code");
    await dialog.getByRole("button", { name: "Move once this is cleared" }).click();
    await expect(dialog.locator('[data-move-state="waiting_credential"]')).toBeVisible();
    await expect(dialog.locator("[data-move-state]")).toContainText(
      `A credential on ${target.name}`,
    );
    await expect
      .poll(async () => (await api(`/v1/relocations?team_id=${team.id}`)).items[0]?.state)
      .toBe("waiting_credential");
    await expect(dialog.locator("[data-ask-link]")).toHaveText(issue.key);

    await api("/v1/organization/keys", {
      method: "POST",
      data: { harness: "claude_code", api_key: "e2e-not-a-real-key" },
    });
    await expect
      .poll(async () => (await api(`/v1/relocations?team_id=${team.id}`)).items[0]?.state, {
        timeout: 60_000,
      })
      .not.toBe("waiting_credential");
    await expect(dialog.locator('[data-move-state="done"]')).toBeVisible({ timeout: 90_000 });
    await expect(dialog.locator(`[data-move-issue="${issue.id}"]`)).toContainText(/Restored|Moved/);
  },
);

const plan = "# Plan\n\nShip on Friday after review.\n";
// A file the deliverable pane reads as plain text, not as a page of Markdown.
const notes = "Release notes\n\nShip on Friday after review.\n";
// The plan already lives on main, so the run's edit is a changed line and not a new file.
const withPlan = withGitHub.extend({
  githubSeed: async ({ browserName: _browserName }, use) => {
    await use({
      repositories: [
        {
          owner: "acme",
          name: "shop",
          branches: [{ name: "main", files: { "docs/plan.md": plan, "docs/notes.txt": notes } }],
        },
      ],
    });
  },
});

acceptance(
  "US-16.1",
  "a Markdown deliverable in the repository has a rendered preview and a rendered diff and follows the pull request flow",
  async ({ page, platform, stub, scratch, githubFake }) => {
    test.setTimeout(240_000);
    const api = await platform.setup();
    await signIn(page, platform);
    await page.goto(`${platform.origin}/settings/github`);
    const section = page.getByRole("region", { name: "GitHub", exact: true });
    await section.getByRole("button", { name: "Create the GitHub App" }).click();
    await expect(page).toHaveURL(/\/settings\/github\?github=created/);
    await section.getByRole("button", { name: "Install on GitHub" }).click();
    await expect(page).toHaveURL(/\/settings\/github\?github=installed/);

    const script = [
      {
        when: "Revise the plan",
        steps: [
          {
            do: "tool",
            name: "shell",
            input: {
              command: `printf '%s\\n' '# Plan' '' 'Ship on Monday after review.' > docs/plan.md && printf '%s\\n' 'Release notes' '' 'Ship on Monday after review.' > docs/notes.txt && git add docs/plan.md docs/notes.txt && git -c user.name=Rivet -c user.email=rivet@example.invalid commit --quiet -m 'Revise the plan' && git push --quiet origin HEAD:refs/heads/plan`,
            },
          },
          {
            do: "tool",
            server: "gremlet",
            name: "pull_request_create",
            input: { head: "plan", title: "Revise the plan", body: "Takes the plan to Monday." },
          },
          { do: "say", text: "pull-request-submitted-mark" },
        ],
      },
    ];
    const scriptFile = resolve(scratch, "pull-request-script.json");
    await writeFile(scriptFile, JSON.stringify({ lead: script, subagents: [] }));
    await api("/v1/organization/keys", {
      method: "POST",
      data: { harness: "codex", api_key: "e2e-not-a-real-key" },
    });
    const workerId = await pairWorker(platform, api, "writer");
    platform.worker("writer").run("--stub-harness", stub.program, "--stub-script", scriptFile);
    await expect
      .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === workerId)?.status)
      .toBe("online");
    const project = await api("/v1/projects", {
      method: "POST",
      status: 201,
      data: {
        name: "Shop",
        key: "SHOP",
        repository: {
          provider: "github",
          remote_url: `${githubFake.url}acme/shop.git`,
          default_branch: "main",
        },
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
    const issue = await createIssue(api, {
      title: "Revise the plan",
      project_id: project.id,
      assignee_team_id: team.id,
    });

    await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
    await expect
      .poll(async () => (await api(`/v1/runs?issue=${issue.id}`)).items[0]?.state, {
        timeout: 120_000,
      })
      .toBe("ended");
    await expect(
      page
        .getByRole("log", { name: "Conversation" })
        .getByText("pull-request-submitted-mark", { exact: true }),
    ).toBeVisible({ timeout: 120_000 });
    const recorded = () =>
      api(`/v1/issues/${issue.id}/deliverables`).then(
        (deliverables) =>
          deliverables.items.find((item) => item.pull_request)?.pull_request ?? null,
      );
    await expect
      .poll(async () => (await recorded())?.number ?? null, { timeout: 30_000 })
      .not.toBeNull();
    const pull = await recorded();
    expect(pull.url).toContain("/acme/shop/pull/");
    await expect
      .poll(async () => (await api(`/v1/issues/${issue.id}`)).status, { timeout: 30_000 })
      .toBe("in_review");
    await expect
      .poll(
        async () =>
          (await api(`/v1/issues/${issue.id}/changes`)).repositories[0]?.committed.find(
            (file) => file.path === "docs/plan.md",
          )?.document?.after ?? null,
        { timeout: 30_000 },
      )
      .not.toBeNull();

    await page.reload();
    await expect(page.getByText("In review", { exact: true })).toBeVisible();
    await page.getByRole("tab", { name: /^Changes/ }).click();
    const line = page.locator(`[data-pull-request="${pull.number}"]`);
    await expect(line).toContainText(`Pull request #${pull.number}`);
    await expect(line.locator("[data-pull-request-state=open]")).toBeVisible();
    await expect(line).toContainText(pull.head_sha.slice(0, 7));
    await expect(line.locator("[data-pull-request-review]")).toHaveText("Waiting for review");

    await page
      .locator('[data-changed-file="docs/plan.md"]')
      .getByRole("button", { name: "Read rendered" })
      .click();
    const view = page.locator("[data-changed-document]");
    await expect(view.locator("h1")).toHaveText("Plan");
    await expect(view).toContainText("Ship on Monday after review.");
    await view.getByRole("tab", { name: "What changed" }).click();
    await expect(view.locator("del[data-md-removed]")).toHaveText("Friday");
    await expect(view.locator("ins[data-md-added]")).toHaveText("Monday");
    await view.getByRole("tab", { name: "Source" }).click();
    await expect(view.locator("[data-diff-line=add] [data-diff-text]").first()).toContainText(
      "Monday",
    );
    await view.getByRole("button", { name: "Back to the changes" }).click();
    await expect(line).toBeVisible();

    // A text file that is not Markdown reads as its own text, and its change reads as lines.
    await page
      .locator('[data-changed-file="docs/notes.txt"]')
      .getByRole("button", { name: "Read rendered" })
      .click();
    const plain = page.locator("[data-changed-document]");
    await expect(plain.locator('[data-plain="document"]')).toContainText(
      "Ship on Monday after review.",
    );
    await plain.getByRole("tab", { name: "What changed" }).click();
    await expect(plain.locator('[data-plain="changes"]')).toContainText("Monday");
    await expect(plain.locator('[data-plain-line="add"]')).toContainText("Monday");
    await expect(plain.locator('[data-plain-line="del"]')).toContainText("Friday");
    await plain.getByRole("button", { name: "Back to the changes" }).click();
    await expect(line).toBeVisible();

    await page.getByRole("tab", { name: /^Deliverables/ }).click();
    const card = page.locator("[data-deliverable]", { hasText: "Revise the plan" }).first();
    await expect(card).toHaveAttribute("data-deliverable-state", "submitted");
    await expect(card).toContainText("Pull request");
    await expect(card).toContainText(`#${pull.number}`);
    await card.getByRole("textbox").fill("Add the rollout steps");
    await card.getByRole("button", { name: "Request changes" }).click();
    await expect(card).toHaveAttribute("data-deliverable-state", "changes_requested");
    await expect(card.locator("[data-latest-review]")).toContainText("Add the rollout steps");
  },
  withPlan,
);

acceptance(
  "US-12.4",
  "the issue shows why its team cannot start it, with the one action that clears the cause, for a paused team and an away worker",
  async ({ page, platform, stub, scratch }) => {
    test.setTimeout(180_000);
    const api = await platform.setup();
    const script = resolve(scratch, "runner-script.json");
    await writeFile(script, JSON.stringify({ lead: [], subagents: [] }));
    await api("/v1/organization/keys", {
      method: "POST",
      data: { harness: "codex", api_key: "e2e-not-a-real-key" },
    });
    const workerId = await pairWorker(platform, api, "runner");
    const daemon = platform
      .worker("runner")
      .run("--stub-harness", stub.program, "--stub-script", script);
    await expect
      .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === workerId)?.status)
      .toBe("online");
    const project = await api("/v1/projects", {
      method: "POST",
      status: 201,
      data: { name: "Shop", key: "SHOP" },
    });
    const team = await api("/v1/teams", {
      method: "POST",
      status: 201,
      data: {
        project_id: project.id,
        name: "Core team",
        harness: "codex",
        lead: { name: "Rivet", role_description: "Core team lead" },
      },
    });
    const cause = async (issue) => (await api(`/v1/issues/${issue.id}`)).cannot_run;

    const hold = await api("/v1/holds", {
      method: "POST",
      status: 201,
      data: { team_id: team.id, note: "Freeze." },
    });
    const paused = await createIssue(api, {
      title: "Waits while the team is paused",
      project_id: project.id,
      assignee_team_id: team.id,
    });
    await expect
      .poll(async () => (await cause(paused))?.cause, { timeout: 30_000 })
      .toBe("team_held");
    const pausedCause = await cause(paused);
    expect(pausedCause).toMatchObject({ action: "hold.release", may_act: true });
    expect(pausedCause.text).toContain("paused");

    const { token } = await api("/v1/api-tokens", {
      method: "POST",
      status: 201,
      data: {
        name: "cause check",
        audiences: ["mcp"],
        scopes: ["read"],
        expires_in_days: 30,
      },
    });
    const tool = await fetch(`${platform.origin}/mcp`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        accept: "application/json, text/event-stream",
        "mcp-protocol-version": "2025-06-18",
        authorization: `Bearer ${token}`,
      },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 1,
        method: "tools/call",
        params: { name: "issue_get", arguments: { issue: paused.id } },
      }),
    });
    expect(tool.status).toBe(200);
    const answer = await tool.text();
    expect(answer).toContain("team_held");
    expect(answer).toContain("hold.release");

    await signIn(page, platform);
    await page.goto(`${platform.origin}/issues?issue=${paused.key}`);
    const line = page.getByRole("status").filter({ hasText: "paused" });
    await expect(line).toBeVisible({ timeout: 30_000 });
    await expect(line).toContainText(/paused|held/i);
    const action = page.locator('[data-cause-action="hold.release"]');
    await expect(action).toHaveText("Resume it");
    await expect(action).toHaveAttribute("href", new RegExp(`/teams/${team.id}`));

    await api(`/v1/holds/${hold.id}/release`, { method: "POST", status: 200, data: {} });
    await api(`/v1/teams/${team.id}/update`, {
      method: "POST",
      data: { target_worker_id: workerId },
    });
    await daemon.stop();
    await expect
      .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === workerId)?.status, {
        timeout: 60_000,
      })
      .not.toBe("online");
    const away = await createIssue(api, {
      title: "Waits while its worker is away",
      project_id: project.id,
      assignee_team_id: team.id,
    });
    await expect
      .poll(async () => (await cause(away))?.cause, { timeout: 30_000 })
      .toBe("worker_offline");
    const awayCause = await cause(away);
    expect(awayCause).toMatchObject({
      action: "relocation.start",
      may_act: true,
      actors: "owners and admins, and the member responsible for the team",
    });
    expect(awayCause.text).toContain("away");
    expect(awayCause.text).toContain("moved to another worker");
    const awayTool = await fetch(`${platform.origin}/mcp`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        accept: "application/json, text/event-stream",
        "mcp-protocol-version": "2025-06-18",
        authorization: `Bearer ${token}`,
      },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 2,
        method: "tools/call",
        params: { name: "issue_get", arguments: { issue: away.id } },
      }),
    });
    expect(awayTool.status).toBe(200);
    const awayAnswer = await awayTool.text();
    expect(awayAnswer).toContain("worker_offline");
    expect(awayAnswer).toContain("relocation.start");
    await page.goto(`${platform.origin}/issues?issue=${away.key}`);
    await expect(page.locator('[data-cannot-run="worker_offline"]')).toBeVisible({
      timeout: 30_000,
    });
    await expect(page.getByRole("status").filter({ hasText: "away" })).toContainText(
      awayCause.text,
    );
    const move = page.locator('[data-cause-action="relocation.start"]');
    await expect(move).toHaveText("Move the team");
    await expect(move).toHaveAttribute("href", new RegExp(`/teams/${team.id}\\?tab=settings`));
    await move.click();
    await expect(page.locator("[data-move-open]")).toBeVisible({ timeout: 30_000 });

    // No worker in the pool the team runs in offers its harness: the statement names the pairing.
    const unpooled = await api("/v1/teams", {
      method: "POST",
      status: 201,
      data: {
        project_id: project.id,
        name: "Docs",
        harness: "claude_code",
        target_pool: "mac",
        lead: { name: "Quill", role_description: "Docs lead" },
      },
    });
    const orphan = await createIssue(api, {
      title: "Awaits a worker in its pool",
      project_id: project.id,
      assignee_team_id: unpooled.id,
    });
    await expect
      .poll(async () => (await cause(orphan))?.cause, { timeout: 30_000 })
      .toBe("no_worker");
    const orphanCause = await cause(orphan);
    expect(orphanCause).toMatchObject({
      action: "worker_pairing.confirm",
      may_act: true,
    });
    // The assignment that names the team says the same thing at once.
    const assigned = await api(`/v1/issues/${orphan.id}/assign`, {
      method: "POST",
      data: { team_id: unpooled.id },
    });
    expect(assigned.cannot_run).toMatchObject({
      cause: "no_worker",
      text: orphanCause.text,
      action: "worker_pairing.confirm",
    });
    await page.goto(`${platform.origin}/issues?issue=${orphan.key}`);
    await expect(page.getByRole("status").filter({ hasText: orphanCause.text })).toBeVisible({
      timeout: 30_000,
    });
    await expect(page.locator('[data-cause-action="worker_pairing.confirm"]')).toBeVisible();

    // A worker offers the harness but holds no login for it, and the organization has no key.
    await api(`/v1/teams/${unpooled.id}/update`, {
      method: "POST",
      data: { target_pool: null, target_worker_id: null },
    });
    const docsWorker = await stubWorker(platform, api, "docs-runner", "linux", stub, { script });
    await api(`/v1/teams/${unpooled.id}/update`, {
      method: "POST",
      data: { target_worker_id: docsWorker },
    });
    const unlogged = await createIssue(api, {
      title: "Awaits a login",
      project_id: project.id,
      assignee_team_id: unpooled.id,
    });
    await expect
      .poll(async () => (await cause(unlogged))?.cause, { timeout: 30_000 })
      .toBe("account_missing");
    const unloggedCause = await cause(unlogged);
    expect(unloggedCause).toMatchObject({
      action: "organization_key.set",
      actors: "owners and admins",
    });
    await page.goto(`${platform.origin}/issues?issue=${unlogged.key}`);
    await expect(page.getByRole("status").filter({ hasText: unloggedCause.text })).toBeVisible({
      timeout: 30_000,
    });
    await expect(page.locator('[data-cause-action="organization_key.set"]')).toBeVisible();

    // A team whose run the budget has used up says so, with the raise that clears it.
    const ledger = await api("/v1/projects", {
      method: "POST",
      status: 201,
      data: { name: "Ledger", key: "LDG", default_pool: "linux" },
    });
    const counting = await api("/v1/teams", {
      method: "POST",
      status: 201,
      data: {
        project_id: ledger.id,
        name: "Books",
        harness: "codex",
        lead: { name: "Tally", role_description: "Books lead" },
      },
    });
    await api("/v1/budgets", {
      method: "POST",
      data: { project_id: ledger.id, metric: "runs", period: "day", limit: 1 },
    });
    const spent = await createIssue(api, {
      title: "Spends the last run",
      project_id: ledger.id,
      assignee_team_id: counting.id,
    });
    await expect
      .poll(async () => (await api(`/v1/runs?issue=${spent.id}`)).items[0]?.state, {
        timeout: 120_000,
      })
      .toBe("ended");
    const over = await createIssue(api, {
      title: "Awaits a raise",
      project_id: ledger.id,
      assignee_team_id: counting.id,
    });
    await expect
      .poll(async () => (await cause(over))?.cause, { timeout: 30_000 })
      .toBe("budget_exhausted");
    const overCause = await cause(over);
    expect(overCause).toMatchObject({ action: "budget.set" });
    await page.goto(`${platform.origin}/issues?issue=${over.key}`);
    await expect(page.getByRole("status").filter({ hasText: overCause.text })).toBeVisible({
      timeout: 30_000,
    });
    await expect(page.locator('[data-cause-action="budget.set"]')).toBeVisible();

    // A credential at its limit names the time it resets, and no action but waiting.
    const resetsAt = new Date(Date.now() + 30 * 60_000);
    const limitedWorker = await limitWorker(platform, api, stub, scratch, "cause-limits", resetsAt);
    await codexLogin(platform, api, limitedWorker);
    const limitedTeam = await api("/v1/teams", {
      method: "POST",
      status: 201,
      data: {
        project_id: project.id,
        name: "Limits",
        harness: "codex",
        target_worker_id: limitedWorker,
        lead: { name: "Pinch", role_description: "Limits lead" },
      },
    });
    const hitting = await createIssue(api, {
      title: "hit the limit",
      project_id: project.id,
      assignee_team_id: limitedTeam.id,
    });
    await expect
      .poll(async () => (await api(`/v1/runs?issue=${hitting.id}`)).items[0]?.state, {
        timeout: 120_000,
      })
      .toBe("ended");
    const held = await createIssue(api, {
      title: "Awaits the reset",
      project_id: project.id,
      assignee_team_id: limitedTeam.id,
    });
    await expect
      .poll(async () => (await cause(held))?.cause, { timeout: 30_000 })
      .toBe("account_limited");
    const heldCause = await cause(held);
    expect(Math.abs(Date.parse(heldCause.until) - resetsAt.getTime())).toBeLessThan(2000);
    expect(heldCause).toMatchObject({ action: null });
    await page.goto(`${platform.origin}/issues?issue=${held.key}`);
    const heldLine = page.locator('[data-cannot-run="account_limited"]');
    await expect(heldLine).toBeVisible({ timeout: 30_000 });
    await expect(heldLine.locator("[data-cause-text]")).toHaveText(heldCause.text);
    await expect(heldLine.locator("[data-cause-until]")).toContainText("Back at");
    await expect(page.locator("[data-cause-action]")).toHaveCount(0);

    // A team that delegated the work sees the same statement in the tool's own result.
    const delegation = resolve(scratch, "delegate-script.json");
    await writeFile(
      delegation,
      JSON.stringify({
        lead: [
          {
            when: "Delegate to the blocked team",
            steps: [
              {
                do: "tool",
                server: "gremlet",
                name: "issue_create",
                input: {
                  project_id: project.id,
                  title: "Awaits a worker in its pool",
                  assignee_team_id: unpooled.id,
                },
              },
              { do: "say", text: "delegated-mark" },
            ],
          },
        ],
        subagents: [],
      }),
    );
    const delegating = await stubWorker(platform, api, "delegator", "linux", stub, {
      script: delegation,
    });
    const delegatingTeam = await api("/v1/teams", {
      method: "POST",
      status: 201,
      data: {
        project_id: project.id,
        name: "Delegators",
        harness: "codex",
        target_worker_id: delegating,
        grants: [{ capability: "staffing" }],
        lead: { name: "Relay", role_description: "Relays work" },
      },
    });
    const parent = await createIssue(api, {
      title: "Delegate to the blocked team",
      project_id: project.id,
      assignee_team_id: delegatingTeam.id,
    });
    await expect
      .poll(async () => (await api(`/v1/runs?issue=${parent.id}`)).items[0]?.state, {
        timeout: 120_000,
      })
      .toBe("ended");
    const results = (await api(`/v1/issues/${parent.id}/transcript`)).items
      .filter((event) => event.kind === "tool.result")
      .map((event) => JSON.stringify(event.payload));
    const delegated = (await api(`/v1/issues?project_id=${project.id}&limit=200`)).items.find(
      (item) => item.title === "Awaits a worker in its pool" && item.id !== orphan.id,
    );
    expect(delegated, "the run delegated the work").toBeTruthy();
    const delegatedCause = (await api(`/v1/issues/${delegated.id}`)).cannot_run;
    expect(delegatedCause?.text).toBeTruthy();
    expect(results.join("\n")).toContain(delegatedCause.text);
  },
);

acceptance(
  "US-12.10",
  "an issue routing cannot place says at once that nothing will start, and the one whose team cannot run says why",
  async ({ page, platform }) => {
    const api = await platform.setup();
    const project = await api("/v1/projects", {
      method: "POST",
      status: 201,
      data: { name: "Fieldwork", key: "FLD" },
    });
    const team = await api("/v1/teams", {
      method: "POST",
      status: 201,
      data: {
        project_id: project.id,
        name: "Builders",
        harness: "codex",
        lead: { name: "Rivet", role_description: "Leads the team." },
      },
    });
    const file = (title, labels) =>
      createIssue(api, {
        title,
        project_id: project.id,
        ...(labels ? { labels } : {}),
      });
    await signIn(page, platform);
    const main = page.getByRole("main");
    const unplaced = main.locator("[data-unrouted]");

    const bare = await file("Nobody routes this");
    expect(bare.assignee_team_id ?? null).toBeNull();
    await page.goto(`${platform.origin}/issues?issue=${bare.key}`);
    await expect(unplaced).toContainText("nothing will start");

    await api(`/v1/projects/${project.id}/intake`, {
      method: "POST",
      status: 200,
      data: { rules: [{ labels: ["bug"], team_id: team.id }] },
    });
    const stray = await file("No rule takes this one", ["chore"]);
    expect(stray.assignee_team_id ?? null).toBeNull();
    await page.goto(`${platform.origin}/issues?issue=${stray.key}`);
    await expect(unplaced).toContainText("nothing will start");

    await api("/v1/holds", {
      method: "POST",
      status: 201,
      data: { team_id: team.id, note: "Freeze." },
    });
    const placed = await file("This one has a home", ["bug"]);
    expect(placed.assignee_team_id).toBe(team.id);
    const shown = await api(`/v1/issues/${placed.id}`);
    expect(shown.cannot_run, JSON.stringify(shown)).toMatchObject({
      cause: "team_held",
      action: "hold.release",
      may_act: true,
    });
    await page.goto(`${platform.origin}/issues?issue=${placed.key}`);
    await expect(page.getByRole("status").filter({ hasText: /held|paused/i })).toContainText(
      "Nothing runs until someone resumes it",
    );
  },
);

acceptance(
  "US-03.1",
  "an admin invites by link with a role and no email, and the invited person joins from it as that role and lands on the issues list",
  async ({ page, platform, browser }) => {
    const api = await platform.setup();
    const project = await api("/v1/projects", {
      method: "POST",
      status: 201,
      data: { name: "Fieldwork", key: "FLD" },
    });
    await createIssue(api, { title: "The work the new person joins", project_id: project.id });
    await signIn(page, platform);

    await page.goto(platform.origin + "/settings/members");
    const members = page.getByRole("main");
    await expect(members.getByText(/Nothing is sent/)).toBeVisible();
    await members.getByLabel("Role", { exact: true }).selectOption("member");
    await expect(members.getByLabel("Email (optional)")).toHaveValue("");
    await members.getByRole("button", { name: "Make a link" }).click();
    const link = await members.getByLabel("Invitation link").inputValue();
    expect(new URL(link).pathname).toMatch(/^\/invite\/[A-Za-z0-9_-]{43}$/);
    const { items: pending } = await api("/v1/invitations");
    expect(pending).toEqual([expect.objectContaining({ role: "member", email: null })]);

    const invited = await browser.newContext();
    try {
      const guest = await invited.newPage();
      await guest.goto(link);
      await expect(guest.getByRole("heading", { name: /^Join / })).toBeVisible();
      await expect(guest.getByLabel("Email")).toHaveValue("");
      await expect(guest.getByText(/invited you to join as a member/)).toBeVisible();
      await guest.getByLabel("Email").fill("eve@example.test");
      await guest.getByLabel("Name").fill("Eve");
      await guest.getByLabel("Password").fill("a long enough password");
      await guest.getByRole("button", { name: "Join" }).click();
      await expect(guest).toHaveURL(platform.origin + "/issues");
      const issues = guest.getByRole("main");
      await expect(issues.getByRole("heading", { name: "Issues" })).toBeVisible();
      await expect(issues.getByText("The work the new person joins")).toBeVisible();
      await expect(guest.getByRole("heading", { name: "Set up Gremlet" })).toHaveCount(0);

      await guest.goto(platform.origin + "/settings/members");
      const roster = guest.getByRole("main");
      const own = roster.locator("li", { hasText: "Eve" });
      await expect(own.getByText("Member", { exact: true })).toBeVisible();
    } finally {
      await invited.close();
    }

    const signedIn = await browser.newContext();
    try {
      const returning = await signedIn.newPage();
      await signIn(returning, platform, {
        email: "eve@example.test",
        password: "a long enough password",
      });
      await returning.goto(platform.origin + "/settings/members");
      const roster = returning.getByRole("main");
      const own = roster.locator("li", { hasText: "Eve" });
      await expect(own.getByText("Member", { exact: true })).toBeVisible();
      await expect(roster.getByRole("button", { name: "Make a link" })).toHaveCount(0);
    } finally {
      await signedIn.close();
    }

    const { items } = await api("/v1/members");
    expect(items).toEqual(
      expect.arrayContaining([expect.objectContaining({ name: "Eve", role: "member" })]),
    );
    await page.reload();
    await expect(members.locator("li", { hasText: "Eve" })).toBeVisible();
  },
);

acceptance(
  "US-16.2",
  "a file written to the project Drive from a workspace becomes a version with the run that wrote it, the Drive is browsable, and an earlier version restores as a new one",
  async ({ page, platform, stub, scratch }) => {
    test.setTimeout(240_000);
    const api = await platform.setup();
    const script = [
      {
        when: "Plan the launch",
        steps: [
          {
            do: "tool",
            name: "write",
            input: {
              path: "drive/project/reports/plan.md",
              text: "# Plan\n\nShip on Monday.\n",
            },
          },
          { do: "say", text: "drive-done-mark" },
        ],
      },
    ];
    const scriptFile = resolve(scratch, "drive-script.json");
    await writeFile(scriptFile, JSON.stringify({ lead: script, subagents: [] }));
    await api("/v1/organization/keys", {
      method: "POST",
      data: { harness: "codex", api_key: "e2e-not-a-real-key" },
    });
    const workerId = await pairWorker(platform, api, "drifter");
    platform.worker("drifter").run("--stub-harness", stub.program, "--stub-script", scriptFile);
    await expect
      .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === workerId)?.status)
      .toBe("online");
    const project = await api("/v1/projects", {
      method: "POST",
      status: 201,
      data: { name: "Shop", key: "SHOP" },
    });
    const team = await api("/v1/teams", {
      method: "POST",
      status: 201,
      data: {
        project_id: project.id,
        name: "Core team",
        harness: "codex",
        lead: { name: "Rivet", role_description: "Core team lead" },
      },
    });
    const issue = await createIssue(api, {
      title: "Plan the launch",
      project_id: project.id,
      assignee_team_id: team.id,
    });
    const history = () =>
      api("/v1/drive/file/history?scope=project&scope_id=" + project.id + "&path=reports/plan.md");
    await expect
      .poll(async () => (await api("/v1/runs?issue=" + issue.id)).items[0]?.state, {
        timeout: 120_000,
      })
      .toBe("ended");
    const [run] = (await api("/v1/runs?issue=" + issue.id)).items;
    const written = (await history()).versions.find((version) => version.version === 1);
    assert.equal(written.written_by.run_id, run.id, "the version names the run that wrote it");
    assert.equal(written.written_by.team_id, team.id, "and the team it wrote it for");

    await signIn(page, platform);
    await page.goto(`${platform.origin}/drive/project/${project.id}/reports/plan.md`);
    await expect(page.getByRole("heading", { name: "plan.md" })).toBeVisible();
    await expect(page.getByText("Ship on Monday.")).toBeVisible();
    await page.getByRole("button", { name: "Edit", exact: true }).click();
    await page.getByLabel("Text", { exact: true }).fill("# Plan\n\nShip on Tuesday.\n");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByText("Ship on Tuesday.")).toBeVisible();
    await expect(page.getByText(/Version 2/).first()).toBeVisible();

    await page.getByRole("link", { name: "History" }).click();
    const fromRun = page.locator("[data-version='1']");
    await expect(fromRun).toContainText("Rivet");
    await expect(fromRun).toContainText(issue.key);
    await expect(page.locator("[data-version='2']")).toBeVisible();

    await fromRun.getByRole("button", { name: "Restore" }).click();
    await expect(page.getByText("Ship on Monday.")).toBeVisible();
    const read = await api(
      "/v1/drive/file?scope=project&scope_id=" + project.id + "&path=reports/plan.md",
    );
    assert.equal(read.version.version, 3, "a restore is a new version");
    assert.equal(read.version.restored_from_version, 1, "restored from the run's version");
  },
);

acceptance(
  "US-02.1",
  "with the one-time code from the server log the setup page creates the administrator and the organization, then shows the empty-instance checklist",
  async ({ page, platform }) => {
    await page.goto(`${platform.origin}/setup`);
    await fillSetup(page, platform.setupCode);
    await page.getByRole("button", { name: "Create workspace" }).click();
    await expect(page).toHaveURL(`${platform.origin}/welcome`);
    await expect(page.getByRole("heading", { name: "Nobody home yet" })).toBeVisible();
    await expect(page.locator("[data-setup-done]")).toHaveText("Acceptance is set up.");
    const checklist = page.locator("[data-checklist]");
    await expect(checklist.locator("[data-step]")).toHaveCount(5);
    await expect(checklist.locator('[data-step="worker"]')).toHaveAttribute(
      "data-step-state",
      "current",
    );
    await expect(checklist).toContainText("Pair a worker");
    await expect(checklist).not.toContainText("Organization");
    await expect(checklist).not.toContainText("Set up");
    const later = await checklist
      .locator('[data-step-state="locked"]')
      .evaluateAll((steps) => steps.map((step) => step.getAttribute("data-step")));
    expect(later).toEqual(["harness", "repository", "team", "issue"]);
    await expect(
      checklist.locator('[data-step="worker"]').getByRole("link", { name: "Open Workers" }),
    ).toHaveClass(/bg-primary/);
  },
);

acceptance(
  "US-02.3",
  "the checklist shows the worker install command and the model-provider step, and ticks each step from its normal place",
  async ({ page, platform }) => {
    test.setTimeout(180_000);
    const api = await platform.setup();
    await signIn(page, platform);
    await page.goto(`${platform.origin}/welcome`);
    const checklist = page.locator("[data-checklist]");
    const worker = checklist.locator('[data-step="worker"]');
    await expect(worker).toHaveAttribute("data-step-state", "current");
    const command = worker.locator("[data-install-command]");
    await expect(command).toContainText("deploy/install.sh");
    await expect(command).toContainText("gremlet worker pair --server");
    await expect(command).toContainText(platform.origin);
    await expect(command).toContainText("It prints a code. Confirm it in Workers.");
    await expect(checklist.locator('[data-step="harness"]')).toContainText(
      "Sign the worker in to a harness",
    );

    const pairing = platform.worker("checklist").pair();
    await expect.poll(() => pairing.stdout.includes("Pairing code:")).toBe(true);
    const code = pairing.stdout.match(/Pairing code: (\S+)/)[1];
    await api("/v1/worker-pairings/confirm", { method: "POST", status: 201, data: { code } });
    await expect.poll(() => pairing.status).toBe(0);
    platform.worker("checklist").run();
    await expect
      .poll(async () => (await api("/v1/workers")).items[0]?.status, { timeout: 60_000 })
      .toBe("online");
    await page.reload();
    await expect(checklist.locator('[data-step="worker"]')).toHaveAttribute(
      "data-step-state",
      "done",
    );
    await expect(checklist.locator('[data-step="harness"]')).toHaveAttribute(
      "data-step-state",
      "current",
    );

    await page.goto(`${platform.origin}/settings/api-keys`);
    const row = page.getByRole("list", { name: "API keys by harness" }).getByRole("listitem", {
      name: "Codex CLI",
    });
    await row.getByRole("button", { name: "Add key" }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByLabel("API key").fill("e2e-not-a-real-key-0123456789");
    await dialog.getByRole("button", { name: "Save key" }).click();
    await expect(dialog).toBeHidden();
    await page.goto(`${platform.origin}/welcome`);
    await expect(checklist.locator('[data-step="harness"]')).toHaveAttribute(
      "data-step-state",
      "done",
    );
    await expect(checklist.locator('[data-step="repository"]')).toHaveAttribute(
      "data-step-state",
      "current",
    );
  },
);

assert.deepEqual(
  [...implemented].sort(),
  registry
    .filter(
      ({ tag, waitsFor, rustTests, needs, proof }) =>
        tag === "stub" && !waitsFor.length && !rustTests && !needs && !proof,
    )
    .map(({ id }) => id)
    .sort(),
  "Every unblocked stub acceptance ID must have exactly one form of proof",
);
