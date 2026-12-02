import { writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { admin, expect, test } from "./fixtures.mjs";
import { createIssue, pairWorker, runs, startRunWorker } from "./runs.mjs";

const repository = { provider: "git", remote_url: "https://git.example.test/acme/atlas.git" };

async function signIn(page, platform) {
  await page.goto(`${platform.origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill(admin.password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues`);
}

test("smoke/US-22.1 asks the platform what a team move would do before it starts, and shows its sentences", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Atlas", key: "ATL", repository },
  });
  const preview = await api("/v1/templates/gremlet/instantiate-preview", {
    method: "POST",
    data: { project_id: project.id },
  });
  await api("/v1/templates/gremlet/instantiate", {
    method: "POST",
    data: { project_id: project.id, preview_hash: preview.hash },
  });
  const team = (await api(`/v1/teams?project_id=${project.id}`)).items.find(
    (entry) => entry.name === "Development",
  );
  const { token } = await api("/v1/enrollment-tokens", {
    method: "POST",
    status: 201,
    data: { pool: "far" },
  });
  await platform.worker("far-worker").enroll(token);
  const [worker] = (await api("/v1/workers")).items;

  await signIn(page, platform);
  await page.goto(`${platform.origin}/teams/${team.id}?tab=settings`);
  await page.locator("[data-move-open]").click();
  const dialog = page.getByRole("dialog", { name: `Move ${team.name} to another worker` });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("button", { name: /^Move / })).toBeDisabled();
  await dialog.getByLabel("Move to").selectOption(`worker:${worker.id}`);
  await expect(dialog.getByText(/Checking /)).toBeHidden();
  await expect(
    dialog.locator("[data-move-blocking], [data-move-issue], [data-move-refused]").first(),
  ).toBeVisible();
  const plan = await api("/v1/relocations/preflight", {
    method: "POST",
    data: { team_id: team.id, target_worker_id: worker.id },
  });
  for (const blocker of plan.blocking)
    await expect(dialog.locator(`[data-cause="${blocker.cause}"]`).first()).toContainText(
      blocker.text,
    );
});

test("smoke/US-22.1 moves a team to a second worker from its settings and follows the move to done", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(240_000);
  const api = await platform.setup();
  const { team } = await startRunWorker({ platform, api, stub, scratch }, [
    { when: "Move check", steps: [{ do: "say", text: "Done here." }] },
  ]);
  const script = resolve(scratch, "second-script.json");
  await writeFile(script, JSON.stringify({ lead: [], subagents: [] }));
  const secondId = await pairWorker(platform, api, "second");
  platform.worker("second").run("--stub-harness", stub.program, "--stub-script", script);
  await expect
    .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === secondId)?.status)
    .toBe("online");
  const issue = await createIssue(api, {
    title: "Move check",
    project_id: team.project_id,
    assignee_team_id: team.id,
  });
  await expect
    .poll(async () => (await runs(api, issue))[0]?.outcome, { timeout: 30_000 })
    .toBeTruthy();
  const second = (await api("/v1/workers")).items.find((w) => w.id === secondId);

  await signIn(page, platform);
  await page.goto(`${platform.origin}/teams/${team.id}?tab=settings`);
  await page.locator("[data-move-open]").click();
  const dialog = page.locator("[data-move-dialog]");
  await dialog.getByLabel("Move to").selectOption(`worker:${second.id}`);
  const start = dialog.getByRole("button", { name: /^Move Core team/ });
  await expect(start).toBeEnabled();
  await start.click();
  await expect(dialog.locator("[data-move-state]")).toBeVisible();
  await expect(dialog.locator('[data-move-state="done"]')).toBeVisible({ timeout: 90_000 });
  await expect(dialog.locator(`[data-move-issue="${issue.id}"]`)).toContainText(/Restored|Moved/);
  await dialog.getByRole("button", { name: "Close", exact: true }).first().click();
  await expect(page.locator("[data-last-move]")).toContainText(second.name);
});

test("smoke/US-22.1 a move to a worker with no credential waits, links to the ask, and is cancelled from the banner", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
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
    .poll(async () => (await api("/v1/workers")).items.filter((w) => w.status === "online").length)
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
  await expect(dialog.locator('[data-cause="credential_missing"]')).toBeVisible();
  await dialog.getByRole("button", { name: "Move once this is cleared" }).click();
  await expect(dialog.locator('[data-move-state="waiting_credential"]')).toBeVisible();
  const link = dialog.locator("[data-ask-link]");
  await expect(link).toHaveText(issue.key);
  await dialog.getByRole("button", { name: "Close", exact: true }).first().click();

  const banner = page.locator('[data-move-banner="waiting_credential"]');
  await expect(banner.locator("[data-ask-link]")).toHaveText(issue.key);
  await banner.locator("[data-move-cancel]").click();
  await expect(page.locator("[data-move-banner]")).toHaveCount(0);
  const { items } = await api(`/v1/relocations?team_id=${team.id}`);
  expect(items[0].state).toBe("cancelled");
});
