import { admin, expect, test } from "./fixtures.mjs";

const repository = { provider: "git", remote_url: "https://git.example.test/acme/atlas.git" };

async function signIn(page, platform) {
  await page.goto(`${platform.origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill(admin.password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues`);
}

test("smoke/hiring-policy sets the hiring policy, narrows it on a managing team, and hires from its range while its team of that kind is busy, which no worker can run", async ({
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
  const management = (await api(`/v1/teams?project_id=${project.id}`)).items.find(
    (team) => team.name === "Management",
  );
  await signIn(page, platform);

  await page.goto(`${platform.origin}/settings/hiring`);
  const organization = page.locator("[data-hiring-policy]");
  await organization
    .getByRole("spinbutton", { name: "Teams hired on demand under one managing team" })
    .fill("2");
  await organization.getByRole("button", { name: "Save the hiring policy" }).click();
  await expect(organization.getByRole("status")).toContainText("Saved.");
  await expect(
    organization.locator('[data-policy-row="max_on_demand_teams"] [data-in-force]'),
  ).toContainText("2");
  const policies = (await api("/v1/hiring-policies")).items;
  expect(policies.find((policy) => policy.scope === "organization")).toMatchObject({
    max_on_demand_teams: 2,
  });

  await page.goto(`${platform.origin}/teams/${management.id}?tab=settings`);
  const staffing = page.locator("[data-staffing]");
  await expect(staffing.locator("[data-hiring-mode]")).toContainText("Proposes each hire");
  await expect(staffing.locator('[data-range="development"]')).toContainText(
    "1 now · 1 standing · up to 3",
  );

  const narrowed = page.locator("[data-team-hiring-policy] [data-hiring-policy]");
  const onDemand = narrowed.getByRole("spinbutton", {
    name: "Teams hired on demand under one managing team",
  });
  await onDemand.fill("5");
  await narrowed.getByRole("button", { name: "Save the hiring policy" }).click();
  await expect(narrowed.locator('[data-policy-row="max_on_demand_teams"]')).toContainText(
    "Organization says 2. A team can only be narrower: choose 2 or less.",
  );
  await expect(onDemand).toHaveAttribute("aria-invalid", "true");
  await onDemand.fill("1");
  await narrowed.getByRole("button", { name: "Save the hiring policy" }).click();
  await expect(narrowed.getByRole("status")).toContainText("Saved.");
  const inForce = narrowed.locator('[data-policy-row="max_on_demand_teams"] [data-in-force]');
  await expect(inForce).toContainText("1");
  await expect(inForce).toContainText("0 now");
  await expect(inForce).toContainText("Management");

  const development = (await api(`/v1/teams?project_id=${project.id}`)).items.find(
    (team) => team.name === "Development",
  );
  await api("/v1/issues", {
    method: "POST",
    status: 201,
    data: {
      title: "Keep Development busy",
      project_id: project.id,
      assignee_team_id: development.id,
    },
  });
  await staffing
    .locator('[data-range="development"]')
    .getByRole("button", { name: "Hire one" })
    .click();
  const dialog = page.getByRole("dialog", { name: "Hire a development team under Management" });
  await dialog.getByRole("button", { name: "Hire a development team" }).click();
  const card = dialog.locator("[data-hire-request]");
  await expect(card.locator("[data-hire-state]")).toHaveText("Refused");
  await expect(card.locator('[data-refusal="staffing_capacity"]')).toContainText(
    "Nothing could run this team. Nothing was hired.",
  );
  await expect(card.getByRole("link", { name: "Set a key" })).toBeVisible();
  await dialog.getByRole("button", { name: "Close", exact: true }).first().click();
  await expect(dialog).toBeHidden();

  const requests = page.locator("[data-hire-requests]");
  await expect(requests.locator('[data-hire-row="development"] [data-hire-state]')).toHaveText(
    "Refused",
  );
  const [hire] = (await api(`/v1/hires?team_id=${management.id}`)).items;
  expect(hire).toMatchObject({ state: "denied", refusal: { code: "staffing_capacity" } });
});
