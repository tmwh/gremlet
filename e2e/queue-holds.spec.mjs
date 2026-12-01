import { admin, expect, test } from "./fixtures.mjs";

async function setup(platform, page) {
  const api = await platform.setup();
  const create = (path, data) => api(path, { method: "POST", status: 201, data });
  const project = await create("/v1/projects", { name: "Operations", key: "OPS" });
  const team = await create("/v1/teams", {
    project_id: project.id,
    name: "Delivery",
    harness: "codex",
    lead: { name: "Delivery lead" },
  });
  await page.goto(`${platform.origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill(admin.password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues`);
  return {
    api,
    project,
    team,
    createIssue: (title, priority, assignee) =>
      create("/v1/issues", {
        title,
        priority,
        project_id: project.id,
        assignee_team_id: assignee?.id,
      }),
    queue: () => api(`/v1/teams/${team.id}/queue`),
  };
}

function action(page, name) {
  return page.getByRole("main").getByRole("button", { name, exact: true });
}

async function confirm(page, name) {
  await action(page, name).click();
  const dialog = page.getByRole("alertdialog");
  await dialog.getByRole("button", { name, exact: true }).click();
  await expect(dialog).toBeHidden();
}

test("smoke/US-25.5 orders the team queue by priority and age, and releases scoped holds independently", async ({
  page,
  platform,
}) => {
  const { api, project, team, createIssue, queue } = await setup(platform, page);
  const teamUrl = `${platform.origin}/teams/${team.id}?tab=queue`;
  const projectUrl = `${platform.origin}/projects/${project.id}`;
  const main = page.getByRole("main");

  await page.goto(teamUrl);
  await expect(main.getByRole("tab", { name: "Queue", exact: true })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await confirm(page, "Pause team");
  await expect
    .poll(async () => (await queue()).holds)
    .toMatchObject([
      { scope_type: "team", scope_id: team.id, reason: "paused", released_at: null },
    ]);

  const newer = await createIssue("Review release notes", "high");
  const older = await createIssue("Prepare the change log", "high");
  for (const issue of [older, newer]) {
    await api(`/v1/issues/${issue.id}/assign`, { method: "POST", data: { team_id: team.id } });
  }
  const urgent = await createIssue("Restore the service", "urgent", team);
  const paused = await createIssue("Wait for sign-off", "urgent", team);
  await api("/v1/holds", { method: "POST", status: 201, data: { issue: paused.id } });
  const order = [urgent.key, older.key, newer.key];
  expect(await queue()).toMatchObject({
    state: "held",
    active_run: null,
    entries: order.map((issue_key, index) => ({ issue_key, position: index + 1 })),
  });

  await page.reload();
  const panel = main.getByRole("tabpanel", { name: "Queue", exact: true });
  const now = panel.getByRole("region", { name: "Now", exact: true });
  const next = panel.getByRole("region", { name: "Up next", exact: true });
  const notHolding = panel.getByRole("region", { name: "Not holding the team", exact: true });
  await expect(now.getByText("Team: Paused", { exact: true })).toBeVisible();
  await expect(next.getByText(new RegExp(`^(?:${order.join("|")})$`))).toHaveText(order);
  await expect(next.getByText(paused.key, { exact: true })).toHaveCount(0);
  await expect(notHolding.getByRole("link", { name: new RegExp(paused.title) })).toBeVisible();
  await expect(action(page, "Resume team")).toBeVisible();

  await page.goto(projectUrl);
  await confirm(page, "Pause project");
  await expect(action(page, "Resume project")).toBeVisible();
  await page.reload();
  await expect(action(page, "Resume project")).toBeVisible();

  await page.goto(teamUrl);
  await action(page, "Resume team").click();
  await expect.poll(queue).toMatchObject({
    state: "held",
    active_run: null,
    holds: [{ scope_type: "project", scope_id: project.id, reason: "paused", released_at: null }],
    entries: order.map((issue_key) => ({ issue_key })),
  });
  await page.reload();
  await expect(action(page, "Pause team")).toBeVisible();
  await expect(now.getByText("Project: Paused", { exact: true })).toBeVisible();

  await page.goto(projectUrl);
  await action(page, "Resume project").click();
  await expect.poll(queue).toMatchObject({
    holds: [],
    active_run: { issue_key: urgent.key, state: "queued", attempt: 0 },
    entries: [older, newer].map(({ key }) => ({ issue_key: key })),
  });
  await page.reload();
  await expect(action(page, "Pause project")).toBeVisible();
  await page.goto(teamUrl);
  await expect(now.getByRole("link", { name: new RegExp(urgent.title) })).toBeVisible();
});

test("smoke/US-25.5 pauses an issue and stops a queued run until the issue is resumed", async ({
  page,
  platform,
}) => {
  const { api, team, createIssue } = await setup(platform, page);
  const issue = await createIssue("Check the release", "high", team);
  const runs = async () => (await api(`/v1/runs?issue=${issue.id}`)).items;
  const holds = async () => (await api(`/v1/holds?issue=${issue.id}`)).items;
  await expect.poll(runs).toMatchObject([{ state: "queued", attempt: 0 }]);
  const [initial] = await runs();
  await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
  const runControls = page.getByRole("region", { name: "Run controls", exact: true });

  await confirm(page, "Pause issue");
  await expect
    .poll(holds)
    .toMatchObject([
      { scope_type: "issue", scope_id: issue.id, reason: "paused", released_at: null },
    ]);
  await expect.poll(runs).toMatchObject([{ id: initial.id, state: "ended" }]);
  await page.reload();
  await expect(action(page, "Resume issue")).toBeVisible();
  await action(page, "Resume issue").click();
  await expect.poll(holds).toEqual([]);
  await expect.poll(runs).toMatchObject([{ state: "queued" }, { id: initial.id, state: "ended" }]);
  const [resumed] = await runs();

  await confirm(page, "Stop run");
  await expect.poll(runs).toMatchObject([
    { id: resumed.id, state: "ended", outcome: "stopped" },
    { id: initial.id, state: "ended" },
  ]);
  await expect
    .poll(holds)
    .toMatchObject([
      { scope_type: "issue", scope_id: issue.id, reason: "stopped", released_at: null },
    ]);
  await api(`/v1/issues/${issue.id}/comments`, {
    method: "POST",
    status: 201,
    data: { body: "Pick this up after the release." },
  });
  await page.reload();
  await expect(action(page, "Resume issue")).toBeVisible();
  await expect(runControls.getByText("Run stopped", { exact: true })).toBeVisible();
  await expect(action(page, "Stop run")).toHaveCount(0);
  expect(await runs()).toHaveLength(2);

  await action(page, "Resume issue").click();
  await expect.poll(holds).toEqual([]);
  await expect
    .poll(runs)
    .toMatchObject([
      { state: "queued" },
      { id: resumed.id, state: "ended", outcome: "stopped" },
      { id: initial.id, state: "ended" },
    ]);
  await page.reload();
  await expect(action(page, "Pause issue")).toBeVisible();
});
