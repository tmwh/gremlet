import { admin, test as base, expect } from "./fixtures.mjs";

// The instance reaches the fake GitHub, and the fake sends the browser back to the instance.
const test = base.extend({
  platformEnv: async ({ githubFake }, use) => {
    await use((origin) => ({
      GREMLET_PUBLIC_URL: origin,
      GREMLET_GITHUB_URL: githubFake.url,
      GREMLET_GITHUB_API_URL: githubFake.url,
    }));
  },
});

async function signIn(page, origin) {
  await page.goto(`${origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill(admin.password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page).toHaveURL(`${origin}/issues`);
}

test("smoke/US-04.1 Settings → GitHub creates the instance's App and connects an installation through the fake GitHub", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  await signIn(page, platform.origin);
  await page.getByRole("link", { name: "Settings" }).first().click();
  await page
    .getByRole("navigation", { name: "Settings sections" })
    .getByRole("link", { name: "GitHub" })
    .click();
  const section = page.getByRole("region", { name: "GitHub", exact: true });

  const create = section.getByRole("button", { name: "Create the GitHub App" });
  await expect(create).toBeVisible();
  await expect(section.getByLabel("GitHub organization that owns the App")).toBeVisible();
  await expect(section.getByRole("button", { name: "Install on GitHub" })).toHaveCount(0);
  await expect(section.getByRole("heading", { name: "Installations" })).toHaveCount(0);
  expect((await api("/v1/github/app")).app ?? null).toBeNull();

  await create.click();
  await expect(page).toHaveURL(/\/settings\/github\?github=created/);
  await expect(section.getByRole("status")).toHaveText(
    "The GitHub App was created. Install it on the repositories your teams work on.",
  );
  await expect(section.getByRole("link", { name: "Gremlet test" })).toBeVisible();
  await expect(
    section.getByText("This organization has not connected an installation yet."),
  ).toBeVisible();
  await expect(create).toHaveCount(0);
  const { app } = await api("/v1/github/app");
  expect(app).toMatchObject({ name: "Gremlet test", slug: "gremlet-test", owner_login: "acme" });
  expect(JSON.stringify(app)).not.toMatch(/PRIVATE KEY|fake-client-secret|fake-webhook-secret/);

  await section.getByRole("button", { name: "Install on GitHub" }).click();
  await expect(page).toHaveURL(/\/settings\/github\?github=installed/);
  await expect(section.getByRole("status")).toHaveText(
    "The installation is connected to this organization.",
  );
  const row = section.getByRole("listitem").filter({ hasText: "acme" });
  await expect(row).toContainText("selected repositories");
  await expect(row).toContainText("Connected");
  await page.setViewportSize({ width: 320, height: 800 });
  const lines = await row
    .getByText(/selected repositories/)
    .evaluate((el) =>
      Math.round(
        el.getBoundingClientRect().height / Number.parseFloat(getComputedStyle(el).lineHeight),
      ),
    );
  expect(
    lines,
    "the installation's details wrap in at most two lines at 320 px",
  ).toBeLessThanOrEqual(2);
  const { items } = await api("/v1/github/installations");
  expect(items).toMatchObject([{ account_login: "acme", suspended: false }]);
});
