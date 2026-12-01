import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { admin, expect, test } from "./fixtures.mjs";
import { registry } from "./registry.mjs";
import { createIssue, runs, signIn, startRunWorker } from "./runs.mjs";

async function fillSetup(page, code) {
  await page.getByLabel("Setup code").fill(code);
  await page.getByLabel("Full name").fill(admin.name);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password", { exact: true }).fill(admin.password);
  await page.getByLabel("Organization name").fill(admin.organization.name);
  await page.getByLabel("Organization slug").fill(admin.organization.slug);
  await page.getByLabel("Issue key prefix").fill(admin.organization.issue_prefix);
}

const implemented = new Set();
function acceptance(id, title, run) {
  assert(!implemented.has(id), `Duplicate test for ${id}`);
  implemented.add(id);
  test(`${id} ${title}`, run);
}

// A shared worker enrolled into `pool` and running with the stub harness; returns its id once
// it is online.
async function stubWorker(platform, api, name, pool, stub, script = stub.script) {
  const { token } = await api("/v1/enrollment-tokens", {
    method: "POST",
    status: 201,
    data: { pool },
  });
  const worker = platform.worker(name);
  await worker.enroll(token);
  worker.run("--stub-harness", stub.program, "--stub-script", script);
  const id = (await worker.cli("status")).match(/Worker:\s+(\S+)/)[1];
  await expect
    .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === id)?.status)
    .toBe("online");
  return id;
}

// Signs an account in on a worker through the sign-in terminal, typing the stub's code.
async function signInOnWorker(platform, api, accountId, workerId) {
  const terminal = await api("/v1/accounts/sign-in", {
    method: "POST",
    status: 201,
    data: { account_id: accountId, worker_id: workerId },
  });
  const socket = new WebSocket(platform.origin.replace(/^http/, "ws") + terminal.stream_path, [
    "gremlet-terminal.v1",
    terminal.ticket,
  ]);
  socket.binaryType = "arraybuffer";
  return new Promise((resolve, reject) => {
    let seen = "";
    socket.onerror = () => reject(new Error(`terminal failed after: ${seen}`));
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

// The team, account and issue of one run: a codex team in a new project whose issue's title is
// what the stub's script answers to.
async function stubRun(api, { pool, title }) {
  const create = (path, data) => api(path, { method: "POST", status: 201, data });
  const project = await create("/v1/projects", { name: "Core", key: "CORE", default_pool: pool });
  await create("/v1/accounts", {
    harness: "codex",
    kind: "api_key",
    label: "Stub key",
    api_key: "e2e-not-a-real-key",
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
  await rejects({}, /missing field .*database_url/i);
  const diagnostic = /database_url must be a postgres:\/\/ or postgresql:\/\/ URL/;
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
    await page.goto(setup);
    await fillSetup(page, "WRONG-SETUP-CODE");
    await page.getByRole("button", { name: "Create workspace" }).click();
    await expect(page.getByRole("alert")).toContainText("check the current setup code");
    expect(await platform.call("/v1/setup")).toEqual({ required: true });

    await page.getByLabel("Setup code").fill(platform.setupCode);
    await page.getByRole("button", { name: "Create workspace" }).click();
    await expect(page).toHaveURL(`${platform.origin}/issues`);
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
    expect(await worker.cli("doctor")).toMatch(/^ok\s+authentication\s+/m);
    const { items } = await api("/v1/workers");
    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({ pool: "acceptance-pool", owner_member_id: null });
    expect(await worker.cli("status")).toContain(items[0].id);
  },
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

test("smoke/attachment stores a multi-megabyte file on a comment and serves it back", async ({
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
    await main.getByRole("combobox", { name: "Project", exact: true }).selectOption(atlas.id);
    await expect(row(other)).toHaveCount(0);
    await main.getByRole("combobox", { name: "Team", exact: true }).selectOption(core.id);
    await expect(row(issues[1])).toHaveCount(0);
    await expect(row(issues[0])).toBeVisible();
    await main.getByRole("combobox", { name: "Team", exact: true }).selectOption("");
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

test("smoke/US-05.3 shows a personal worker online after pairing and reconnecting across a restart", async ({
  page,
  platform,
}) => {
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
  await worker.cli("stop");
  await expect.poll(() => daemon.status).toBe(0);
});

test("smoke/US-07 signs an account in through the sign-in terminal and forbids unofficial clients", async ({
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

  const account = await api("/v1/accounts", {
    method: "POST",
    status: 201,
    data: { harness: "claude_code", kind: "subscription", label: "Work Claude" },
  });
  expect(account).toMatchObject({ blocked: "needs_acknowledgement", notice: { kind: "terms" } });
  await api("/v1/accounts/acknowledge", {
    method: "POST",
    data: { account_id: account.id, notice_version: account.notice.version },
  });
  const { end, seen } = await signInOnWorker(platform, api, account.id, workerId);
  expect(end).toEqual({ closed: true, exit_code: 0 });
  expect(seen).toContain("Signed in as");
  const presence = async () =>
    (await api("/v1/accounts")).items.find((a) => a.id === account.id).presence;
  await expect
    .poll(presence)
    .toEqual([expect.objectContaining({ worker_id: workerId, state: "signed_in" })]);

  const pi = await api("/v1/accounts", {
    method: "POST",
    status: 201,
    data: { harness: "oh_my_pi", provider: "anthropic", kind: "subscription", label: "Pi Claude" },
  });
  expect(pi.notice.kind).toBe("risk");
  await api("/v1/accounts/acknowledge", {
    method: "POST",
    data: {
      account_id: pi.id,
      notice_version: pi.notice.version,
      confirmation: pi.notice.confirmation,
    },
  });
  await api("/v1/organization/settings", {
    method: "POST",
    data: { unofficial_client_logins: "forbidden" },
  });
  const listed = (await api("/v1/accounts")).items;
  expect(listed.find((a) => a.id === pi.id).blocked).toBe("unofficial_client_forbidden");
  expect(listed.find((a) => a.id === account.id).blocked ?? null).toBeNull();
  await api("/v1/accounts/sign-in", {
    method: "POST",
    status: 403,
    data: { account_id: pi.id, worker_id: workerId },
  });
  await api("/v1/accounts", {
    method: "POST",
    status: 403,
    data: { harness: "oh_my_pi", provider: "openai", kind: "subscription", label: "Pi GPT" },
  });
});

acceptance(
  "US-06.2",
  "sends a project's issues to the workers of its default pool",
  async ({ platform, stub }) => {
    const api = await platform.setup();
    const elsewhere = await stubWorker(platform, api, "elsewhere", "mac", stub);
    const pooled = await stubWorker(platform, api, "pooled", "linux", stub);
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
    const pi = await create("/v1/accounts", {
      harness: "oh_my_pi",
      provider: "anthropic",
      kind: "subscription",
      label: "Pi Claude",
    });
    await api("/v1/accounts/acknowledge", {
      method: "POST",
      data: {
        account_id: pi.id,
        notice_version: pi.notice.version,
        confirmation: pi.notice.confirmation,
      },
    });
    const { end } = await signInOnWorker(platform, api, pi.id, workerId);
    expect(end).toEqual({ closed: true, exit_code: 0 });
    await expect
      .poll(async () => (await api("/v1/accounts")).items.find((a) => a.id === pi.id).presence)
      .toEqual([expect.objectContaining({ worker_id: workerId, state: "signed_in" })]);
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

// A shared stub worker in pool "linux" whose lead, on an issue titled "hit the limit", reaches its
// account's limit once per account home (never on an API key) with the window resetting at
// `resetsAt`, and then finishes.
async function limitWorker(platform, api, stub, scratch, resetsAt) {
  const script = resolve(scratch, "limit-script.json");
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
        { when: "limit window resets", steps: [{ do: "say", text: "back after the reset" }] },
      ],
      subagents: [],
    }),
  );
  return stubWorker(platform, api, "limits", "linux", stub, script);
}

// A codex subscription account, acknowledged and signed in on the worker.
async function subscription(platform, api, workerId, label) {
  const account = await api("/v1/accounts", {
    method: "POST",
    status: 201,
    data: { harness: "codex", kind: "subscription", label },
  });
  await api("/v1/accounts/acknowledge", {
    method: "POST",
    data: { account_id: account.id, notice_version: account.notice.version },
  });
  const { end } = await signInOnWorker(platform, api, account.id, workerId);
  expect(end).toEqual({ closed: true, exit_code: 0 });
  await expect
    .poll(async () => (await api("/v1/accounts")).items.find((a) => a.id === account.id).presence)
    .toEqual([expect.objectContaining({ worker_id: workerId, state: "signed_in" })]);
  return account;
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

// What a person sees of an issue's runs: each run with the account of each attempt, and the
// notices on the issue.
async function limitView(api, issueId) {
  const session = await api(`/v1/issues/${issueId}/session`);
  const events = (await api(`/v1/issues/${issueId}/transcript?limit=200`)).items;
  return {
    runs: session.runs.map((run) => ({
      outcome: run.outcome ?? null,
      accounts: run.attempts.map((attempt) => attempt.account_id),
    })),
    notices: events.filter((e) => e.kind === "notice").map((e) => e.payload.code),
    said: events.filter((e) => e.kind === "message").map((e) => e.payload.text),
  };
}

acceptance(
  "US-23.2",
  "never moves a run to a second subscription account of the same provider by default",
  async ({ platform, stub, scratch }) => {
    const api = await platform.setup();
    const resetsAt = new Date(Date.now() + 60 * 60_000);
    const workerId = await limitWorker(platform, api, stub, scratch, resetsAt);
    const first = await subscription(platform, api, workerId, "First ChatGPT");
    const second = await subscription(platform, api, workerId, "Second ChatGPT");
    const issue = await codexTeam(api);

    const limited = await issue("hit the limit");
    await expect
      .poll(async () => (await limitView(api, limited.id)).runs, { timeout: 30_000 })
      .toEqual([{ outcome: "waiting", accounts: [first.id] }]);
    expect((await limitView(api, limited.id)).notices).toContain("account_limit_wait");
    const [window] = (await api("/v1/accounts")).items.find((a) => a.id === first.id).limits;
    expect(window).toMatchObject({ window: "turn", source: "limit_error" });
    expect(Math.abs(Date.parse(window.limited_until) - resetsAt.getTime())).toBeLessThan(1000);

    const next = await issue("other work");
    await expect
      .poll(async () => (await api(`/v1/runs?issue=${next.id}`)).items[0]?.blocked_reason, {
        timeout: 30_000,
      })
      .toBe("account_limited");
    expect((await limitView(api, next.id)).runs).toEqual([{ outcome: null, accounts: [] }]);
    const sessions = await Promise.all(
      [limited, next].map((i) => api(`/v1/issues/${i.id}/session`)),
    );
    const used = sessions.flatMap((s) =>
      s.runs.flatMap((r) => r.attempts.map((a) => a.account_id)),
    );
    expect(used).not.toContain(second.id);
  },
);

test("smoke/US-23.1 moves a limited run to an allowed API key, or waits for the reset and starts again", async ({
  platform,
  stub,
  scratch,
}) => {
  const api = await platform.setup();
  const resetsAt = new Date(Date.now() + 20_000);
  const workerId = await limitWorker(platform, api, stub, scratch, resetsAt);
  const plan = await subscription(platform, api, workerId, "ChatGPT plan");
  const issue = await codexTeam(api);

  const waiting = await issue("hit the limit");
  await expect
    .poll(async () => (await limitView(api, waiting.id)).runs, { timeout: 30_000 })
    .toEqual([{ outcome: "waiting", accounts: [plan.id] }]);
  expect((await limitView(api, waiting.id)).notices).toContain("account_limit_wait");
  await expect
    .poll(async () => (await limitView(api, waiting.id)).runs, { timeout: 60_000 })
    .toEqual([
      { outcome: "waiting", accounts: [plan.id] },
      { outcome: "finished", accounts: [plan.id] },
    ]);
  expect((await limitView(api, waiting.id)).said).toContain("back after the reset");

  const key = await api("/v1/accounts", {
    method: "POST",
    status: 201,
    data: {
      harness: "codex",
      kind: "api_key",
      label: "Fallback key",
      api_key: "e2e-not-a-real-key",
    },
  });
  const fallback = await api("/v1/accounts/routing", {
    method: "POST",
    data: { account_id: key.id, allow_as_fallback: true },
  });
  expect(fallback.allow_as_fallback).toBe(true);
  const second = await subscription(platform, api, workerId, "Second plan");
  await api("/v1/accounts/routing", {
    method: "POST",
    data: { account_id: second.id, routing_order: 0 },
  });
  const moved = await issue("hit the limit again");
  await expect
    .poll(async () => (await limitView(api, moved.id)).runs, { timeout: 30_000 })
    .toEqual([{ outcome: "finished", accounts: [second.id, key.id] }]);
  const view = await limitView(api, moved.id);
  expect(view.notices).toContain("account_limit_moved");
  expect(view.said).toContain("done after the limit");
});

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
  await stubWorker(platform, api, "steady", "linux", stub, script);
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

    await platform.restart();
    for (const { page } of views) {
      await expect(page.getByText(/^Reconnecting\./)).toBeVisible({ timeout: 10_000 });
    }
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
    const memberLabel = `mem_…${member.memberId.slice(-4)}`;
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

    const { items } = await api(`/v1/issues/${issue.id}/transcript`);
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
    expect(byComment.get("steer-mark").delivery_state).toBe("accepted");
    expect(byComment.get("interrupt-mark").delivery_state).toBe("accepted");

    await expect(strip).toHaveCount(0, { timeout: 30_000 });
    await expect(
      log.getByRole("article", { name: "You" }).filter({ hasText: "queued-mark edited" }),
    ).toBeVisible();
    await context.close();
  },
);

assert.deepEqual(
  [...implemented].sort(),
  registry
    .filter(
      ({ tag, waitsFor, rustTests, needs }) =>
        tag === "stub" && !waitsFor.length && !rustTests && !needs,
    )
    .map(({ id }) => id)
    .sort(),
  "Every unblocked stub acceptance ID must have exactly one test, here or in Rust",
);
